use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rand::RngCore;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION, USER_AGENT};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use crate::cipher::{Cipher, cdc_checksum, extract_algo_id_from_zsm};

use super::ProtocolError;
use super::error_code::{AuthErrorKind, lookup_error_code};
use super::xml::{
    build_keep_or_term_xml, build_login_xml, build_ticket_xml, extract_html_redirect,
    extract_portal_econfig, extract_xml_tag, normalize_auth_server,
};

pub const MACOS_USER_AGENT: &str = "CCTP/macdy/5019";
pub const MACOS_OSTAG: &str = "macOS,14.4";
pub const DEFAULT_AUTH_SERVERS: [&str; 2] = ["14.146.227.141:7001", "121.8.177.212:7001"];
pub const DEFAULT_PORTAL_IP: Ipv4Addr = Ipv4Addr::new(125, 88, 59, 131);
pub const DEFAULT_PROBE_URLS: [&str; 7] = [
    "http://189.cn/",
    "http://captive.apple.com/hotspot-detect.html",
    "http://www.msftconnecttest.com/connecttest.txt",
    "http://wifi.vivo.com.cn/generate_204",
    "http://connect.rom.miui.com/generate_204",
    "http://connectivitycheck.platform.hicloud.com/generate_204",
    "http://202.69.4.32/generate_204",
];

/// Local IPv4 the OS would use to reach `target` (UDP connect, no packets sent).
pub fn local_ipv4_toward(target: Ipv4Addr) -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    sock.connect((target, 80)).ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

fn is_fake_ip(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.octets()[0] == 198 && (v4.octets()[1] & 0xFE) == 18)
}

const PROBE_REQ_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_REDIRECT_HOPS: usize = 8;
const INIT_SESSION_MAX_ATTEMPTS: usize = 24;
const INIT_SESSION_MAX_NON_ZSM: usize = 3;
const TICKET_ZSM_MAX_ATTEMPTS: usize = 12;

/// Fallback DNS mappings matching `ESurfingClient-CVersion` `NetClient.c`.
const FIXED_HOSTS: &[(&str, &[&str])] = &[
    ("connect.rom.miui.com", &["202.69.4.32", "220.181.104.183"]),
    (
        "connectivitycheck.platform.hicloud.com",
        &["183.61.185.93", "125.88.255.53"],
    ),
    ("enet.10000.gd.cn", &["125.88.59.131", "61.140.12.23"]),
];

fn fixed_ips_for_host(host: &str) -> Option<&'static [&'static str]> {
    FIXED_HOSTS
        .iter()
        .find(|(h, _)| h.eq_ignore_ascii_case(host))
        .map(|(_, ips)| *ips)
}

/// DNS resolver that tries system DNS (preferring IPv4) and falls back to `FIXED_HOSTS`.
pub(crate) struct FallbackDnsResolver;

impl Resolve for FallbackDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let lookup = tokio::time::timeout(
                Duration::from_secs(2),
                tokio::net::lookup_host((host.as_str(), 0)),
            )
            .await;
            if let Ok(Ok(addrs)) = lookup {
                let all: Vec<SocketAddr> = addrs.collect();
                let v4: Vec<SocketAddr> = all.iter().copied().filter(SocketAddr::is_ipv4).collect();
                if !v4.is_empty() {
                    let iter: Addrs = Box::new(v4.into_iter());
                    return Ok(iter);
                }
                if fixed_ips_for_host(&host).is_none() && !all.is_empty() {
                    let iter: Addrs = Box::new(all.into_iter());
                    return Ok(iter);
                }
            }

            if let Some(ips) = fixed_ips_for_host(&host) {
                let addrs: Vec<SocketAddr> = ips
                    .iter()
                    .filter_map(|ip| ip.parse::<IpAddr>().ok())
                    .map(|ip| SocketAddr::new(ip, 0))
                    .collect();
                if !addrs.is_empty() {
                    let iter: Addrs = Box::new(addrs.into_iter());
                    return Ok(iter);
                }
            }

            Err(Box::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("DNS lookup failed for {host}"),
            )) as Box<dyn std::error::Error + Send + Sync>)
        })
    }
}

/// Format an error along with its `source()` chain so TCP/DNS causes appear in logs.
pub(crate) fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut cur = err.source();
    while let Some(cause) = cur {
        let msg = cause.to_string();
        if !msg.is_empty() {
            out.push_str(": ");
            out.push_str(&msg);
        }
        cur = cause.source();
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionIdentity {
    pub client_id: String,
    pub host_name: String,
    pub mac_addr: String,
    pub user_agent: String,
    pub ostag: String,
}

impl SessionIdentity {
    pub fn random_macos() -> Self {
        let mut rng = rand::thread_rng();
        let mut host_bytes = [0u8; 5];
        rng.fill_bytes(&mut host_bytes);
        host_bytes[0] &= 0xFE;

        let mut mac_bytes = [0u8; 6];
        rng.fill_bytes(&mut mac_bytes);
        mac_bytes[0] &= 0xFE;

        Self {
            client_id: Uuid::new_v4().to_string(),
            host_name: hex::encode(host_bytes),
            mac_addr: format!(
                "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                mac_bytes[0], mac_bytes[1], mac_bytes[2], mac_bytes[3], mac_bytes[4], mac_bytes[5]
            ),
            user_agent: MACOS_USER_AGENT.to_string(),
            ostag: MACOS_OSTAG.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalParams {
    pub portal_url: String,
    pub wlanuserip: String,
    pub wlanacip: String,
    pub school_id: String,
    pub school_domain: String,
    pub area: String,
    pub discovered_servers: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ActiveSession {
    pub server_base: String,
    pub algo_id: String,
    pub cipher: Cipher,
    pub ticket: String,
    pub keep_url: String,
    pub term_url: String,
    pub keep_retry_secs: u64,
    pub identity: SessionIdentity,
    pub client_ip: String,
    pub ac_ip: String,
    pub school_id: String,
    pub school_domain: String,
    pub area: String,
    pub authed_at: Instant,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogoutState {
    pub algo_id: String,
    pub term_url: String,
    pub ticket: String,
    pub client_ip: String,
    pub identity: SessionIdentity,
    pub school_id: String,
    pub school_domain: String,
    pub area: String,
}

impl LogoutState {
    pub fn from_session(session: &ActiveSession) -> Self {
        Self {
            algo_id: session.algo_id.clone(),
            term_url: session.term_url.clone(),
            ticket: session.ticket.clone(),
            client_ip: session.client_ip.clone(),
            identity: session.identity.clone(),
            school_id: session.school_id.clone(),
            school_domain: session.school_domain.clone(),
            area: session.area.clone(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ProtocolError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ProtocolError::Io(e.to_string()))?;
        }
        let json = serde_json::to_string(self).map_err(|e| ProtocolError::Io(e.to_string()))?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, json).map_err(|e| ProtocolError::Io(e.to_string()))?;
        std::fs::rename(&tmp, path).map_err(|e| ProtocolError::Io(e.to_string()))?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Option<Self>, ProtocolError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let state = serde_json::from_str(&text)
                    .map_err(|e| ProtocolError::Io(format!("invalid logout state: {e}")))?;
                Ok(Some(state))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ProtocolError::Io(e.to_string())),
        }
    }

    pub fn clear(path: &Path) {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Debug, Clone)]
pub struct StudentClient {
    http: reqwest::Client,
    op_timeout_secs: u64,
}

impl StudentClient {
    pub fn new(connect_timeout: Duration, op_timeout: Duration) -> Result<Self, ProtocolError> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .dns_resolver(Arc::new(FallbackDnsResolver))
            // Campus BRAS redirect engines match `Host:` case-sensitively; hyper writes
            // lowercase header names by default, which makes them skip the 302 hijack.
            .http1_title_case_headers()
            .connect_timeout(connect_timeout)
            .timeout(op_timeout)
            .build()
            .map_err(|e| ProtocolError::Http(format_error_chain(&e)))?;
        Ok(Self {
            http,
            op_timeout_secs: op_timeout.as_secs().max(1),
        })
    }

    /// Detect the captive portal URL, extract `wlanuserip`/`wlanacip`, school headers, and EConfig nodes.
    pub async fn detect_portal(&self, probe_urls: &[&str]) -> Result<PortalParams, ProtocolError> {
        self.detect_portal_with_trace(probe_urls, |_| {}).await
    }

    /// Detect the captive portal while emitting hop-by-hop diagnostic lines to `trace`.
    pub async fn detect_portal_with_trace<F>(
        &self,
        probe_urls: &[&str],
        mut trace: F,
    ) -> Result<PortalParams, ProtocolError>
    where
        F: FnMut(String),
    {
        let identity = SessionIdentity::random_macos();
        let mut missing_param: Option<&'static str> = None;
        let mut all_failed_with_error = !probe_urls.is_empty();

        let ip_to_portal = local_ipv4_toward(DEFAULT_PORTAL_IP);
        let ip_to_public = local_ipv4_toward(Ipv4Addr::new(114, 114, 114, 114));
        trace(format!(
            "[诊断] 本机出口 IP（→门户 125.88.59.131）: {ip_to_portal:?}，（→公网 114.114.114.114）: {ip_to_public:?}"
        ));

        for &probe in probe_urls {
            let mut school_id = String::new();
            let mut school_domain = String::new();
            let mut area = String::new();
            let mut wlanuserip = extract_query_param(probe, "wlanuserip");
            let mut wlanacip = extract_query_param(probe, "wlanacip");
            let mut portal_url_candidate = if wlanuserip.is_some() || wlanacip.is_some() {
                Some(probe.to_string())
            } else {
                None
            };

            if let Ok(parsed) = Url::parse(probe)
                && let Some(host) = parsed.host_str()
                && host.parse::<IpAddr>().is_err()
            {
                match tokio::time::timeout(
                    Duration::from_secs(2),
                    tokio::net::lookup_host((host, 80)),
                )
                .await
                {
                    Ok(Ok(iter)) => {
                        let addrs: Vec<SocketAddr> = iter.collect();
                        trace(format!("[诊断] DNS {host} -> {addrs:?}"));
                        if addrs.iter().any(|a| is_fake_ip(&a.ip())) {
                            trace(format!(
                                "[诊断] {host} 解析到 198.18.0.0/15（疑似 Clash 等代理/TUN 的 fake-ip），请关闭代理或 TUN 模式后重试"
                            ));
                        }
                    }
                    _ => {
                        trace(format!("[诊断] DNS {host} 解析失败/超时"));
                    }
                }
            }

            trace(format!("[探测] 请求探测地址: {probe}"));
            let resp = match self
                .http
                .get(probe)
                .timeout(PROBE_REQ_TIMEOUT)
                .header(USER_AGENT, &identity.user_agent)
                .header(
                    ACCEPT,
                    "text/html,text/xml,application/xhtml+xml,application/x-javascript,*/*",
                )
                .header("Client-ID", &identity.client_id)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    trace(format!(
                        "[探测] 请求失败 ({probe}): {}",
                        format_error_chain(&e)
                    ));
                    continue;
                }
            };
            all_failed_with_error = false;

            capture_school_headers(
                resp.headers(),
                &mut school_id,
                &mut school_domain,
                &mut area,
            );
            let status = resp.status().as_u16();
            let loc_opt = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            trace(format!(
                "[探测] 响应 {probe} -> HTTP {status}, location={loc_opt:?}, school_id={school_id:?}, domain={school_domain:?}, area={area:?}"
            ));

            if status == 204 {
                trace(format!(
                    "[探测] {probe} 返回公网直通响应 (HTTP {status})，当前网络已联网"
                ));
                return Err(ProtocolError::AlreadyOnline);
            }

            let mut current_url: Option<String> = None;
            let mut last_body = String::new();
            let mut skip_hops = false;

            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if let Some(loc) = loc_opt.as_deref()
                    && let Ok(resolved) = resolve_url(probe, loc)
                {
                    if wlanuserip.is_none() {
                        wlanuserip = extract_query_param(&resolved, "wlanuserip");
                    }
                    if wlanacip.is_none() {
                        wlanacip = extract_query_param(&resolved, "wlanacip");
                    }
                    if portal_url_candidate.is_none() && url_carries_portal_params(&resolved) {
                        portal_url_candidate = Some(resolved.clone());
                    }
                    trace(format!("[探测] 命中 HTTP 重定向 -> {resolved}"));
                    current_url = Some(resolved);
                }
            } else if status == 200
                && let Ok(body) = resp.text().await
            {
                let is_apple_success =
                    probe.contains("captive.apple.com") && body.contains("<TITLE>Success</TITLE>");
                let is_msft_success = probe.contains("msftconnecttest.com")
                    && body.contains("Microsoft Connect Test");
                if is_apple_success || is_msft_success {
                    trace(format!(
                        "[探测] {probe} 返回公网直通响应 (HTTP {status})，当前网络已联网"
                    ));
                    return Err(ProtocolError::AlreadyOnline);
                }

                if let Some(next_ref) = extract_html_redirect(&body)
                    && let Ok(resolved) = resolve_url(probe, &next_ref)
                {
                    if wlanuserip.is_none() {
                        wlanuserip = extract_query_param(&resolved, "wlanuserip");
                    }
                    if wlanacip.is_none() {
                        wlanacip = extract_query_param(&resolved, "wlanacip");
                    }
                    if portal_url_candidate.is_none() && url_carries_portal_params(&resolved) {
                        portal_url_candidate = Some(resolved.clone());
                    }
                    trace(format!(
                        "[探测] 命中 HTML/JS 重定向 -> {resolved} (raw={next_ref})"
                    ));
                    current_url = Some(resolved);
                } else if body.contains("config.campus.js.chinatelecom.com") {
                    trace(format!(
                        "[探测] 探测响应直接包含 EConfig 配置块 ({} bytes)",
                        body.len()
                    ));
                    last_body = body;
                    current_url = Some(probe.to_string());
                    skip_hops = true;
                } else {
                    trace(format!(
                        "[探测] HTTP 200 未识别到重定向 ({} bytes), 片段: {}",
                        body.len(),
                        summarize_body(&body, 400)
                    ));
                    continue;
                }
            } else {
                trace(format!("[探测] 非重定向状态码 HTTP {status}"));
                continue;
            }

            let Some(mut url) = current_url else {
                continue;
            };

            if !skip_hops {
                for hop in 1..=MAX_REDIRECT_HOPS {
                    trace(format!("[探测] 第 {hop} 跳请求: {url}"));
                    let resp = match self
                        .http
                        .get(&url)
                        .timeout(PROBE_REQ_TIMEOUT)
                        .header(USER_AGENT, &identity.user_agent)
                        .header(
                            ACCEPT,
                            "text/html,text/xml,application/xhtml+xml,application/x-javascript,*/*",
                        )
                        .header("Client-ID", &identity.client_id)
                        .send()
                        .await
                    {
                        Ok(r) => r,
                        Err(e) => {
                            if wlanuserip.is_some() && wlanacip.is_some() {
                                trace(format!(
                                    "[探测] 第 {hop} 跳异常，但已从前置跳转提取到门户参数，停止继续跳转: {}",
                                    format_error_chain(&e)
                                ));
                                break;
                            }
                            trace(format!(
                                "[探测] 第 {hop} 跳请求失败 ({url}): {}",
                                format_error_chain(&e)
                            ));
                            break;
                        }
                    };

                    capture_school_headers(
                        resp.headers(),
                        &mut school_id,
                        &mut school_domain,
                        &mut area,
                    );
                    let status = resp.status().as_u16();
                    let loc_opt = resp
                        .headers()
                        .get(LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    trace(format!(
                        "[探测] 第 {hop} 跳响应 -> HTTP {status}, location={loc_opt:?}, school_id={school_id:?}, domain={school_domain:?}, area={area:?}"
                    ));

                    if matches!(status, 301 | 302 | 303 | 307 | 308) {
                        let Some(loc) = loc_opt else {
                            break;
                        };
                        let Ok(next) = resolve_url(&url, &loc) else {
                            break;
                        };
                        if wlanuserip.is_none() {
                            wlanuserip = extract_query_param(&next, "wlanuserip");
                        }
                        if wlanacip.is_none() {
                            wlanacip = extract_query_param(&next, "wlanacip");
                        }
                        if portal_url_candidate.is_none() && url_carries_portal_params(&next) {
                            portal_url_candidate = Some(next.clone());
                        }
                        trace(format!("[探测] 第 {hop} 跳 HTTP 重定向 -> {next}"));
                        if next == url {
                            break;
                        }
                        url = next;
                        continue;
                    }

                    if status == 200 {
                        let body = match resp.text().await {
                            Ok(b) => b,
                            Err(e) => {
                                trace(format!(
                                    "[探测] 第 {hop} 跳读取响应体失败: {}",
                                    format_error_chain(&e)
                                ));
                                break;
                            }
                        };
                        if let Some(next_ref) = extract_html_redirect(&body)
                            && let Ok(next) = resolve_url(&url, &next_ref)
                            && next != url
                        {
                            if wlanuserip.is_none() {
                                wlanuserip = extract_query_param(&next, "wlanuserip");
                            }
                            if wlanacip.is_none() {
                                wlanacip = extract_query_param(&next, "wlanacip");
                            }
                            if portal_url_candidate.is_none() && url_carries_portal_params(&next) {
                                portal_url_candidate = Some(next.clone());
                            }
                            trace(format!(
                                "[探测] 第 {hop} 跳 HTML/JS 重定向 -> {next} (raw={next_ref})"
                            ));
                            url = next;
                            continue;
                        }
                        trace(format!(
                            "[探测] 第 {hop} 跳到达终点页面 ({} bytes), 片段: {}",
                            body.len(),
                            summarize_body(&body, 500)
                        ));
                        if portal_url_candidate.is_none() {
                            portal_url_candidate = Some(url.clone());
                        }
                        last_body = body;
                        break;
                    }

                    if wlanuserip.is_some() && wlanacip.is_some() {
                        trace(format!(
                            "[探测] 第 {hop} 跳异常，但已从前置跳转提取到门户参数，停止继续跳转 (HTTP {status})"
                        ));
                    } else {
                        trace(format!("[探测] 第 {hop} 跳异常状态码 HTTP {status}"));
                    }
                    break;
                }
            }

            let econfig = extract_portal_econfig(&last_body);
            if skip_hops
                && portal_url_candidate.is_none()
                && let Some(ticket_url) = econfig.ticket_url.as_deref()
                && let Some(node) = extract_query_param(ticket_url, "portal_node")
            {
                portal_url_candidate = Some(node);
            }
            let mut discovered_servers = econfig.cluster_servers;
            if let Some(norm) = normalize_auth_server(&url)
                && norm.ends_with(":7001")
                && !discovered_servers.contains(&norm)
            {
                discovered_servers.push(norm);
            }

            let wlanuserip_opt = wlanuserip
                .take()
                .or_else(|| extract_query_param(&url, "wlanuserip"))
                .or_else(|| {
                    econfig
                        .ticket_url
                        .as_deref()
                        .and_then(|t| extract_query_param(t, "wlanuserip"))
                });

            let wlanacip_opt = wlanacip
                .take()
                .or_else(|| extract_query_param(&url, "wlanacip"))
                .or_else(|| {
                    econfig
                        .ticket_url
                        .as_deref()
                        .and_then(|t| extract_query_param(t, "wlanacip"))
                });

            trace(format!(
                "[探测] 解析汇总: final_url={url}, portal_url={portal_url_candidate:?}, userip={wlanuserip_opt:?}, acip={wlanacip_opt:?}, ticket_url={:?}, auth_url={:?}, servers={discovered_servers:?}",
                econfig.ticket_url, econfig.auth_url
            ));

            match (wlanuserip_opt, wlanacip_opt) {
                (Some(wlanuserip), Some(wlanacip)) => {
                    return Ok(PortalParams {
                        portal_url: portal_url_candidate.unwrap_or(url),
                        wlanuserip,
                        wlanacip,
                        school_id,
                        school_domain,
                        area,
                        discovered_servers,
                    });
                }
                (None, _) => missing_param = Some("wlanuserip"),
                (Some(_), None) => missing_param = Some("wlanacip"),
            }
            trace("[探测] 当前探测地址未获取到完整校园网参数，尝试下一个探测地址...".into());
        }

        if all_failed_with_error {
            trace("[诊断] 所有外网探测均超时/失败：网关未返回认证重定向。可能原因：①已在其他设备/客户端登录本账号或本机已认证 ②本机运行了代理/VPN/TUN ③网线/无线未连到校园网认证网段".into());
        }

        Err(missing_param.map_or(
            ProtocolError::PortalNotFound,
            ProtocolError::MissingPortalParam,
        ))
    }

    /// Execute `init_session -> ticket.cgi -> auth.cgi` across candidate servers with failover.
    pub async fn login_with_failover(
        &self,
        portal: &PortalParams,
        username: &str,
        password: &str,
        candidate_servers: &[String],
    ) -> Result<ActiveSession, ProtocolError> {
        if candidate_servers.is_empty() {
            return Err(ProtocolError::NoAuthServers);
        }

        let mut last_err = ProtocolError::NoAuthServers;

        for server in candidate_servers {
            let server_base = if server.starts_with("http://") || server.starts_with("https://") {
                server.trim_end_matches('/').to_string()
            } else {
                format!("http://{}", server.trim_end_matches('/'))
            };

            match self
                .login_single_server(&server_base, portal, username, password)
                .await
            {
                Ok(session) => return Ok(session),
                Err(err) => {
                    if let ProtocolError::ServerRejected { kind, .. } = &err
                        && kind.stops_failover()
                    {
                        return Err(err);
                    }
                    last_err = err;
                }
            }
        }

        Err(last_err)
    }

    async fn login_single_server(
        &self,
        server_base: &str,
        portal: &PortalParams,
        username: &str,
        password: &str,
    ) -> Result<ActiveSession, ProtocolError> {
        let ticket_url = format!(
            "{}/ticket.cgi?wlanuserip={}&wlanacip={}",
            server_base, portal.wlanuserip, portal.wlanacip
        );
        let auth_url = format!("{}/auth.cgi", server_base);
        let keep_url = format!("{}/keep.cgi", server_base);
        let term_url = format!("{}/term.cgi", server_base);

        let mut identity = SessionIdentity::random_macos();
        let (algo_id, cipher) = self
            .init_session(&ticket_url, &mut identity, portal)
            .await?;

        let (algo_id, cipher, ticket) = self
            .get_ticket(&ticket_url, &mut identity, algo_id, cipher, portal)
            .await?;

        let local_time = format_local_time();
        let login_xml = build_login_xml(
            &identity.user_agent,
            &identity.client_id,
            &ticket,
            &local_time,
            username,
            password,
        );
        let encrypted = cipher.encrypt(&login_xml);
        let resp = self
            .post_with_transient_retry(&auth_url, &encrypted, &identity, &algo_id, portal)
            .await?;

        if resp.status != 200 {
            return Err(server_error_from_response(&resp));
        }

        let plain = cipher.decrypt(&String::from_utf8_lossy(&resp.body))?;
        let keep_retry_raw = extract_xml_tag(&plain, "keep-retry")?
            .ok_or_else(|| ProtocolError::InvalidXml("missing <keep-retry>".into()))?;
        let keep_retry_secs = adjust_keep_retry(
            keep_retry_raw.trim().parse::<u64>().unwrap_or(60),
            self.op_timeout_secs,
        );

        Ok(ActiveSession {
            server_base: server_base.to_string(),
            algo_id,
            cipher,
            ticket,
            keep_url,
            term_url,
            keep_retry_secs,
            identity,
            client_ip: portal.wlanuserip.clone(),
            ac_ip: portal.wlanacip.clone(),
            school_id: portal.school_id.clone(),
            school_domain: portal.school_domain.clone(),
            area: portal.area.clone(),
            authed_at: Instant::now(),
        })
    }

    async fn init_session(
        &self,
        ticket_url: &str,
        identity: &mut SessionIdentity,
        portal: &PortalParams,
    ) -> Result<(String, Cipher), ProtocolError> {
        let mut non_zsm_streak = 0usize;

        for _ in 0..INIT_SESSION_MAX_ATTEMPTS {
            // macOS channel (chn = 5) uses an empty POST body for initial ZSM negotiation.
            let resp = self
                .post_with_transient_retry(
                    ticket_url,
                    "",
                    identity,
                    "00000000-0000-0000-0000-000000000000",
                    portal,
                )
                .await?;

            if resp.status != 200 || resp.body.is_empty() {
                return Err(server_error_from_response(&resp));
            }

            let looks_like_zsm = resp.body.len() >= 4 && &resp.body[..3] == b"001";
            if let Ok(algo_id) = extract_algo_id_from_zsm(&resp.body)
                && let Ok(cipher) = Cipher::from_algo_id(&algo_id)
            {
                return Ok((algo_id, cipher));
            }

            if !looks_like_zsm {
                non_zsm_streak += 1;
                if non_zsm_streak >= INIT_SESSION_MAX_NON_ZSM {
                    return Err(ProtocolError::InvalidZsmResponse);
                }
            } else {
                non_zsm_streak = 0;
            }
            *identity = SessionIdentity::random_macos();
        }

        Err(ProtocolError::InvalidZsmResponse)
    }

    async fn get_ticket(
        &self,
        ticket_url: &str,
        identity: &mut SessionIdentity,
        mut algo_id: String,
        mut cipher: Cipher,
        portal: &PortalParams,
    ) -> Result<(String, Cipher, String), ProtocolError> {
        let mut updates = 0usize;

        for _ in 0..TICKET_ZSM_MAX_ATTEMPTS {
            let local_time = format_local_time();
            let xml = build_ticket_xml(
                &identity.user_agent,
                &identity.client_id,
                &local_time,
                &identity.host_name,
                &portal.wlanuserip,
                &identity.mac_addr,
                &identity.ostag,
                "",
            );
            let encrypted = cipher.encrypt(&xml);
            let resp = self
                .post_with_transient_retry(ticket_url, &encrypted, identity, &algo_id, portal)
                .await?;

            if resp.status != 200 || resp.body.is_empty() {
                return Err(server_error_from_response(&resp));
            }

            let is_zsm = resp.body.len() >= 4 && &resp.body[..3] == b"001";
            if resp.error_code.as_deref() == Some("200") && is_zsm {
                if let Ok(new_algo_id) = extract_algo_id_from_zsm(&resp.body)
                    && let Ok(new_cipher) = Cipher::from_algo_id(&new_algo_id)
                {
                    updates += 1;
                    if updates > 2 {
                        return Err(ProtocolError::TooManyAlgoRotations);
                    }
                    algo_id = new_algo_id;
                    cipher = new_cipher;
                    continue;
                }

                *identity = SessionIdentity::random_macos();
                let (re_algo, re_cipher) = self.init_session(ticket_url, identity, portal).await?;
                algo_id = re_algo;
                cipher = re_cipher;
                continue;
            }

            let plain = cipher.decrypt(&String::from_utf8_lossy(&resp.body))?;
            let ticket = extract_xml_tag(&plain, "ticket")?
                .ok_or_else(|| ProtocolError::InvalidXml("missing <ticket>".into()))?;
            return Ok((algo_id, cipher, ticket));
        }

        Err(ProtocolError::TooManyAlgoRotations)
    }

    pub async fn heartbeat(&self, session: &mut ActiveSession) -> Result<u64, ProtocolError> {
        let local_time = format_local_time();
        let xml = build_keep_or_term_xml(
            &session.identity.user_agent,
            &session.identity.client_id,
            &local_time,
            &session.identity.host_name,
            &session.client_ip,
            &session.ticket,
            &session.identity.mac_addr,
            &session.identity.ostag,
        );
        let encrypted = session.cipher.encrypt(&xml);
        let portal_view = PortalParams {
            portal_url: String::new(),
            wlanuserip: session.client_ip.clone(),
            wlanacip: session.ac_ip.clone(),
            school_id: session.school_id.clone(),
            school_domain: session.school_domain.clone(),
            area: session.area.clone(),
            discovered_servers: Vec::new(),
        };

        let resp = self
            .post_with_transient_retry(
                &session.keep_url,
                &encrypted,
                &session.identity,
                &session.algo_id,
                &portal_view,
            )
            .await?;

        if resp.status != 200 || resp.body.is_empty() {
            return Err(server_error_from_response(&resp));
        }

        let plain = session
            .cipher
            .decrypt(&String::from_utf8_lossy(&resp.body))?;
        let interval_raw = extract_xml_tag(&plain, "interval")?
            .ok_or_else(|| ProtocolError::InvalidXml("missing <interval>".into()))?;
        let interval = adjust_keep_retry(
            interval_raw.trim().parse::<u64>().unwrap_or(60),
            self.op_timeout_secs,
        );
        session.keep_retry_secs = interval;
        Ok(interval)
    }

    pub async fn term(&self, session: &ActiveSession) -> Result<(), ProtocolError> {
        let state = LogoutState::from_session(session);
        self.term_from_state(&state).await
    }

    pub async fn term_from_state(&self, state: &LogoutState) -> Result<(), ProtocolError> {
        let cipher = Cipher::from_algo_id(&state.algo_id)?;
        let local_time = format_local_time();
        let xml = build_keep_or_term_xml(
            &state.identity.user_agent,
            &state.identity.client_id,
            &local_time,
            &state.identity.host_name,
            &state.client_ip,
            &state.ticket,
            &state.identity.mac_addr,
            &state.identity.ostag,
        );
        let encrypted = cipher.encrypt(&xml);
        let headers = build_post_headers(
            &encrypted,
            &state.identity,
            &state.algo_id,
            &state.school_id,
            &state.school_domain,
            &state.area,
        );

        let result = self
            .http
            .post(&state.term_url)
            .headers(headers)
            .body(encrypted)
            .send()
            .await;

        match result {
            Ok(resp) if matches!(resp.status().as_u16(), 200 | 204 | 302) => Ok(()),
            // Some BRAS gateways immediately close the connection after receiving term.cgi.
            Err(err) if err.is_request() && !err.is_connect() && !err.is_timeout() => Ok(()),
            Ok(resp) => Err(ProtocolError::UnexpectedStatus(resp.status().as_u16())),
            Err(err) => Err(ProtocolError::Http(format_error_chain(&err))),
        }
    }

    pub async fn recover_previous_logout(&self, state_path: &Path) -> bool {
        let Ok(Some(state)) = LogoutState::load(state_path) else {
            return false;
        };
        let ok = self.term_from_state(&state).await.is_ok();
        LogoutState::clear(state_path);
        ok
    }

    async fn post_with_transient_retry(
        &self,
        url: &str,
        body: &str,
        identity: &SessionIdentity,
        algo_id: &str,
        portal: &PortalParams,
    ) -> Result<RawResponse, ProtocolError> {
        let mut resp = self.post_once(url, body, identity, algo_id, portal).await?;
        if matches!(resp.status, 502..=504) && resp.error_code.is_none() {
            tokio::time::sleep(Duration::from_millis(300)).await;
            resp = self.post_once(url, body, identity, algo_id, portal).await?;
        }
        Ok(resp)
    }

    async fn post_once(
        &self,
        url: &str,
        body: &str,
        identity: &SessionIdentity,
        algo_id: &str,
        portal: &PortalParams,
    ) -> Result<RawResponse, ProtocolError> {
        let headers = build_post_headers(
            body,
            identity,
            algo_id,
            &portal.school_id,
            &portal.school_domain,
            &portal.area,
        );
        let resp = self
            .http
            .post(url)
            .headers(headers)
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| ProtocolError::Http(format_error_chain(&e)))?;

        let status = resp.status().as_u16();
        let error_code = resp
            .headers()
            .get("error-code")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let sub_error = resp
            .headers()
            .get("sub-error")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ProtocolError::Http(format_error_chain(&e)))?
            .to_vec();

        Ok(RawResponse {
            status,
            error_code,
            sub_error,
            body: bytes,
        })
    }
}

struct RawResponse {
    status: u16,
    error_code: Option<String>,
    sub_error: Option<String>,
    body: Vec<u8>,
}

fn server_error_from_response(resp: &RawResponse) -> ProtocolError {
    if resp.error_code.is_some() || resp.sub_error.is_some() {
        let (kind, msg) = lookup_error_code(resp.error_code.as_deref(), resp.sub_error.as_deref());
        ProtocolError::ServerRejected {
            kind,
            error_code: resp.error_code.clone(),
            sub_error: resp.sub_error.clone(),
            message: msg.unwrap_or("服务端拒绝认证").to_string(),
        }
    } else {
        ProtocolError::UnexpectedStatus(resp.status)
    }
}

fn build_post_headers(
    body: &str,
    identity: &SessionIdentity,
    algo_id: &str,
    school_id: &str,
    school_domain: &str,
    area: &str,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let checksum = cdc_checksum(body);
    if let Ok(v) = HeaderValue::from_str(&checksum) {
        headers.insert("CDC-Checksum", v);
    }
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-www-form-urlencoded"),
    );
    if let Ok(v) = HeaderValue::from_str(&identity.user_agent) {
        headers.insert(USER_AGENT, v);
    }
    headers.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,text/xml,application/xhtml+xml,application/x-javascript,*/*",
        ),
    );
    if let Ok(v) = HeaderValue::from_str(&identity.client_id) {
        headers.insert("Client-ID", v);
    }
    if let Ok(v) = HeaderValue::from_str(algo_id) {
        headers.insert("Algo-ID", v);
    }
    if let Ok(v) = HeaderValue::from_str(school_id) {
        headers.insert("CDC-SchoolId", v);
    }
    if let Ok(v) = HeaderValue::from_str(school_domain) {
        headers.insert("CDC-Domain", v);
    }
    if let Ok(v) = HeaderValue::from_str(area) {
        headers.insert("CDC-Area", v);
    }
    headers
}

fn capture_school_headers(
    headers: &HeaderMap,
    school_id: &mut String,
    school_domain: &mut String,
    area: &mut String,
) {
    for (name, value) in headers {
        let Ok(val) = value.to_str() else {
            continue;
        };
        let norm: String = name
            .as_str()
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let trimmed = val.trim();
        if trimmed.is_empty() {
            continue;
        }
        match norm.as_str() {
            "schoolid" if school_id.is_empty() => *school_id = trimmed.to_string(),
            "domain" if school_domain.is_empty() => *school_domain = trimmed.to_string(),
            "area" if area.is_empty() => *area = trimmed.to_string(),
            _ => {}
        }
    }
}

fn resolve_url(base: &str, reference: &str) -> Result<String, ProtocolError> {
    let base_url = Url::parse(base).map_err(|e| ProtocolError::Http(e.to_string()))?;
    base_url
        .join(reference)
        .map(|u| u.to_string())
        .map_err(|e| ProtocolError::Http(e.to_string()))
}

fn summarize_body(body: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    let mut count = 0usize;
    let mut truncated = false;

    for ch in body.chars() {
        let mapped = match ch {
            '\r' | '\n' | '\t' => ' ',
            other => other,
        };
        if mapped.is_whitespace() {
            if prev_space || out.is_empty() {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        if count >= max_chars {
            truncated = true;
            break;
        }
        out.push(mapped);
        count += 1;
    }

    let trimmed = out.trim_end();
    if truncated {
        format!("{trimmed}...")
    } else {
        trimmed.to_string()
    }
}

fn url_carries_portal_params(raw_url: &str) -> bool {
    extract_query_param(raw_url, "wlanuserip").is_some()
        || extract_query_param(raw_url, "wlanacip").is_some()
}

fn extract_query_param(raw_url: &str, key: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.into_owned())
        .filter(|v| !v.is_empty())
}

fn adjust_keep_retry(raw_secs: u64, op_timeout_secs: u64) -> u64 {
    let margin = op_timeout_secs.saturating_mul(5);
    if raw_secs < margin {
        raw_secs
    } else {
        raw_secs - margin
    }
}

/// Format current Unix time (UTC+8 China Standard Time) as `YYYY-MM-DD HH:MM:SS`.
pub fn format_local_time() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 8 * 3600;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02}")
}

#[allow(dead_code)]
fn _keep_enum_reachable(kind: AuthErrorKind) -> bool {
    kind.stops_failover()
}
