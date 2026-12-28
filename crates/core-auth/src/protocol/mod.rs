pub mod client;
pub mod error_code;
pub mod xml;

use thiserror::Error;

use crate::cipher::CipherError;

pub use client::{
    ActiveSession, DEFAULT_AUTH_SERVERS, DEFAULT_PORTAL_IP, DEFAULT_PROBE_URLS, LogoutState,
    PortalParams, SessionIdentity, StudentClient, local_ipv4_toward,
};
pub use error_code::AuthErrorKind;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("cipher error: {0}")]
    Cipher(#[from] CipherError),
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("captive portal not detected")]
    PortalNotFound,
    #[error("当前网络已连通互联网，未触发校园网认证重定向（若需重新探测请先断开校园网或热点）")]
    AlreadyOnline,
    #[error("missing portal parameter: {0}")]
    MissingPortalParam(&'static str),
    #[error("no available authentication servers")]
    NoAuthServers,
    #[error("unexpected HTTP status: {0}")]
    UnexpectedStatus(u16),
    #[error("invalid ZSM negotiation response")]
    InvalidZsmResponse,
    #[error("too many Algo-ID rotations")]
    TooManyAlgoRotations,
    #[error("invalid XML response: {0}")]
    InvalidXml(String),
    #[error("server rejected ({error_code:?}/{sub_error:?}): {message}")]
    ServerRejected {
        kind: AuthErrorKind,
        error_code: Option<String>,
        sub_error: Option<String>,
        message: String,
    },
    #[error("I/O error: {0}")]
    Io(String),
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::xml::{escape_xml, extract_html_redirect, extract_portal_econfig, extract_xml_tag};
    use super::*;
    use crate::cipher::Cipher;

    fn make_zsm(algo_id: &str) -> Vec<u8> {
        let mut z = b"001".to_vec();
        z.push(4);
        z.extend_from_slice(b"meta");
        z.push(algo_id.len() as u8);
        z.extend_from_slice(algo_id.as_bytes());
        z
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, String, Vec<u8>) {
        let mut buf = vec![0u8; 8192];
        let mut total = 0usize;
        let header_end;
        loop {
            let n = stream.read(&mut buf[total..]).await.unwrap();
            if n == 0 {
                return (String::new(), String::new(), Vec::new());
            }
            total += n;
            if let Some(pos) = buf[..total].windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let first_line = head.lines().next().unwrap_or("");
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();

        let content_len = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.eq_ignore_ascii_case("content-length") {
                    v.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);

        while total < header_end + content_len {
            let n = stream.read(&mut buf[total..]).await.unwrap();
            if n == 0 {
                break;
            }
            total += n;
        }
        let body = buf[header_end..total.min(header_end + content_len)].to_vec();
        (method, path, body)
    }

    async fn write_http_response(
        stream: &mut tokio::net::TcpStream,
        status: &str,
        extra_headers: &[(&str, &str)],
        body: &[u8],
    ) {
        let mut resp = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for &(k, v) in extra_headers {
            resp.push_str(&format!("{k}: {v}\r\n"));
        }
        resp.push_str("\r\n");
        stream.write_all(resp.as_bytes()).await.unwrap();
        stream.write_all(body).await.unwrap();
    }

    async fn spawn_mock<F, Fut>(handler: F) -> String
    where
        F: Fn(String, String, Vec<u8>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = (String, Vec<(String, String)>, Vec<u8>)> + Send,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let h = Arc::clone(&handler);
                tokio::spawn(async move {
                    let (method, path, body) = read_http_request(&mut stream).await;
                    if method.is_empty() {
                        return;
                    }
                    let (status, hdrs, resp_body) = h(method, path, body).await;
                    let hdr_refs: Vec<(&str, &str)> =
                        hdrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                    write_http_response(&mut stream, &status, &hdr_refs, &resp_body).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn detect_portal_follows_302_and_meta_refresh() {
        let base_holder = Arc::new(tokio::sync::OnceCell::<String>::new());
        let bh = Arc::clone(&base_holder);
        let base = spawn_mock(move |_m, path, _b| {
            let bh = Arc::clone(&bh);
            async move {
                let b = bh.get().unwrap();
                if path == "/probe" {
                    (
                        "302 Found".into(),
                        vec![("Location".into(), format!("{b}/bounce"))],
                        Vec::new(),
                    )
                } else if path == "/bounce" {
                    let html = format!(
                        "<html><head><meta http-equiv=\"refresh\" content=\"0;url={b}/portal?wlanuserip=10.1.2.3&wlanacip=10.9.8.7\"></head></html>"
                    );
                    ("200 OK".into(), vec![], html.into_bytes())
                } else if path.starts_with("/portal") {
                    let html = "<!--//config.campus.js.chinatelecom.com\n<server-clusters servers=\"14.146.227.141:7001,121.8.177.212:7001\"></server-clusters>\n//config.campus.js.chinatelecom.com-->";
                    (
                        "200 OK".into(),
                        vec![("SchoolId".into(), "221".into()), ("Domain".into(), "gd".into())],
                        html.as_bytes().to_vec(),
                    )
                } else {
                    ("404 Not Found".into(), vec![], Vec::new())
                }
            }
        })
        .await;
        base_holder.set(base.clone()).unwrap();

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let probe = format!("{base}/probe");
        let portal = client.detect_portal(&[&probe]).await.unwrap();
        assert_eq!(portal.wlanuserip, "10.1.2.3");
        assert_eq!(portal.wlanacip, "10.9.8.7");
        assert_eq!(portal.school_id, "221");
        assert_eq!(portal.school_domain, "gd");
        assert_eq!(portal.discovered_servers.len(), 2);
    }

    #[tokio::test]
    async fn detect_portal_preserves_params_from_intermediate_hop_case_insensitively() {
        let base_holder = Arc::new(tokio::sync::OnceCell::<String>::new());
        let bh = Arc::clone(&base_holder);
        let base = spawn_mock(move |_m, path, _b| {
            let bh = Arc::clone(&bh);
            async move {
                let b = bh.get().unwrap();
                if path == "/probe" {
                    (
                        "302 Found".into(),
                        vec![(
                            "Location".into(),
                            format!("{b}/hop?wlanUserIp=10.2.3.4&wlanAcIp=10.8.7.6"),
                        )],
                        Vec::new(),
                    )
                } else if path.starts_with("/hop") {
                    (
                        "302 Found".into(),
                        vec![("Location".into(), format!("{b}/final"))],
                        Vec::new(),
                    )
                } else if path == "/final" {
                    ("200 OK".into(), vec![], b"<html></html>".to_vec())
                } else {
                    ("404 Not Found".into(), vec![], Vec::new())
                }
            }
        })
        .await;
        base_holder.set(base.clone()).unwrap();

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let probe = format!("{base}/probe");
        let portal = client.detect_portal(&[&probe]).await.unwrap();
        assert_eq!(portal.wlanuserip, "10.2.3.4");
        assert_eq!(portal.wlanacip, "10.8.7.6");
    }

    #[tokio::test]
    async fn detect_portal_with_trace_records_hops_and_handles_direct_econfig() {
        let base_holder = Arc::new(tokio::sync::OnceCell::<String>::new());
        let bh = Arc::clone(&base_holder);
        let base = spawn_mock(move |_m, path, _b| {
            let bh = Arc::clone(&bh);
            async move {
                let b = bh.get().unwrap();
                if path == "/probe" {
                    (
                        "302 Found".into(),
                        vec![("Location".into(), format!("{b}/bounce"))],
                        Vec::new(),
                    )
                } else if path == "/bounce" {
                    let html = format!(
                        "<html><head><meta http-equiv=\"refresh\" content=\"0;url={b}/portal?wlanuserip=10.1.2.3&wlanacip=10.9.8.7\"></head></html>"
                    );
                    ("200 OK".into(), vec![], html.into_bytes())
                } else if path.starts_with("/portal") {
                    ("200 OK".into(), vec![], b"<html>ok</html>".to_vec())
                } else if path == "/direct" {
                    let html = "<!--//config.campus.js.chinatelecom.com\n<ticket-url><![CDATA[http://14.146.227.141:7001/ticket.cgi?wlanuserip=10.3.3.3&wlanacip=10.4.4.4]]></ticket-url>\n//config.campus.js.chinatelecom.com-->";
                    ("200 OK".into(), vec![], html.as_bytes().to_vec())
                } else {
                    ("404 Not Found".into(), vec![], Vec::new())
                }
            }
        })
        .await;
        base_holder.set(base.clone()).unwrap();

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let probe = format!("{base}/probe");
        let mut traces = Vec::new();
        let portal = client
            .detect_portal_with_trace(&[&probe], |line| traces.push(line))
            .await
            .unwrap();
        assert_eq!(portal.wlanuserip, "10.1.2.3");
        assert_eq!(portal.wlanacip, "10.9.8.7");
        assert!(traces.iter().any(|l| l.contains("命中 HTTP 重定向")));
        assert!(traces.iter().any(|l| l.contains("HTML/JS 重定向")));
        assert!(traces.iter().any(|l| l.contains("解析汇总")));

        let direct = format!("{base}/direct");
        let mut direct_traces = Vec::new();
        let direct_portal = client
            .detect_portal_with_trace(&[&direct], |line| direct_traces.push(line))
            .await
            .unwrap();
        assert_eq!(direct_portal.wlanuserip, "10.3.3.3");
        assert_eq!(direct_portal.wlanacip, "10.4.4.4");
        assert_eq!(
            direct_portal.discovered_servers,
            vec!["14.146.227.141:7001"]
        );
        assert!(
            direct_traces
                .iter()
                .any(|l| l.contains("直接包含 EConfig 配置块"))
        );
    }

    #[tokio::test]
    async fn detect_portal_skips_non_portal_redirect_and_succeeds_on_next_probe() {
        let base_holder = Arc::new(tokio::sync::OnceCell::<String>::new());
        let bh = Arc::clone(&base_holder);
        let base = spawn_mock(move |_m, path, _b| {
            let bh = Arc::clone(&bh);
            async move {
                let b = bh.get().unwrap();
                if path == "/probe1" {
                    (
                        "302 Found".into(),
                        vec![("Location".into(), format!("{b}/public_home"))],
                        Vec::new(),
                    )
                } else if path == "/public_home" {
                    ("200 OK".into(), vec![], b"<html>home</html>".to_vec())
                } else if path == "/probe2" {
                    (
                        "302 Found".into(),
                        vec![(
                            "Location".into(),
                            format!("{b}/portal?wlanacip=10.0.0.1&wlanuserip=10.0.0.2"),
                        )],
                        Vec::new(),
                    )
                } else if path.starts_with("/portal") {
                    ("200 OK".into(), vec![], b"<html>login</html>".to_vec())
                } else {
                    ("404 Not Found".into(), vec![], Vec::new())
                }
            }
        })
        .await;
        base_holder.set(base.clone()).unwrap();

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let p1 = format!("{base}/probe1");
        let p2 = format!("{base}/probe2");
        let portal = client.detect_portal(&[&p1, &p2]).await.unwrap();
        assert_eq!(portal.wlanacip, "10.0.0.1");
        assert_eq!(portal.wlanuserip, "10.0.0.2");
    }

    #[tokio::test]
    async fn detect_portal_reports_already_online_on_204() {
        let base = spawn_mock(move |_m, _path, _b| async move {
            ("204 No Content".into(), vec![], Vec::new())
        })
        .await;

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let probe = format!("{base}/generate_204");
        let err = client.detect_portal(&[&probe]).await.unwrap_err();
        assert!(matches!(err, ProtocolError::AlreadyOnline));
    }

    #[tokio::test]
    async fn failover_and_algo_rotation_full_lifecycle() {
        const ALGO1: &str = "634D7C6F-581F-47CC-959C-D9265EDAB9B4";
        const ALGO2: &str = "E366503B-B6E5-40A5-BCE1-39001D18D90E";

        let primary_hits = Arc::new(AtomicUsize::new(0));
        let ph = Arc::clone(&primary_hits);
        let primary = spawn_mock(move |_m, _p, _b| {
            let ph = Arc::clone(&ph);
            async move {
                ph.fetch_add(1, Ordering::SeqCst);
                ("502 Bad Gateway".into(), vec![], Vec::new())
            }
        })
        .await;

        let rotated = Arc::new(AtomicUsize::new(0));
        let rot = Arc::clone(&rotated);
        let secondary = spawn_mock(move |_m, path, body| {
            let rot = Arc::clone(&rot);
            async move {
                if path.starts_with("/ticket.cgi") && body.is_empty() {
                    ("200 OK".into(), vec![], make_zsm(ALGO1))
                } else if path.starts_with("/ticket.cgi") {
                    if rot.fetch_add(1, Ordering::SeqCst) == 0 {
                        (
                            "200 OK".into(),
                            vec![("Error-Code".into(), "200".into())],
                            make_zsm(ALGO2),
                        )
                    } else {
                        let c2 = Cipher::from_algo_id(ALGO2).unwrap();
                        let enc = c2.encrypt("<response><ticket>TKT-999</ticket></response>");
                        ("200 OK".into(), vec![], enc.into_bytes())
                    }
                } else if path == "/auth.cgi" {
                    let c2 = Cipher::from_algo_id(ALGO2).unwrap();
                    let req = c2.decrypt(&String::from_utf8_lossy(&body)).unwrap();
                    assert!(req.contains("p&amp;w&lt;1&gt;"));
                    let enc = c2.encrypt("<response><keep-retry>120</keep-retry></response>");
                    ("200 OK".into(), vec![], enc.into_bytes())
                } else if path == "/keep.cgi" {
                    let c2 = Cipher::from_algo_id(ALGO2).unwrap();
                    let enc = c2.encrypt("<response><interval>180</interval></response>");
                    ("200 OK".into(), vec![], enc.into_bytes())
                } else if path == "/term.cgi" {
                    ("200 OK".into(), vec![], b"OK".to_vec())
                } else {
                    ("404 Not Found".into(), vec![], Vec::new())
                }
            }
        })
        .await;

        let portal = PortalParams {
            portal_url: format!("{secondary}/portal"),
            wlanuserip: "10.0.0.2".into(),
            wlanacip: "10.0.0.1".into(),
            school_id: "221".into(),
            school_domain: "gd".into(),
            area: "020".into(),
            discovered_servers: vec![],
        };

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let mut session = client
            .login_with_failover(&portal, "user1", "p&w<1>", &[primary, secondary])
            .await
            .unwrap();

        assert!(primary_hits.load(Ordering::SeqCst) >= 2); // initial + 1 transient retry
        assert_eq!(session.algo_id, ALGO2);
        assert_eq!(session.ticket, "TKT-999");
        assert_eq!(session.keep_retry_secs, 110); // 120 - 2*5

        let next_interval = client.heartbeat(&mut session).await.unwrap();
        assert_eq!(next_interval, 170);

        // Verify LogoutState save/load/clear
        let tmp_state =
            std::env::temp_dir().join(format!("3surfing_logout_{}.json", uuid::Uuid::new_v4()));
        let ls = LogoutState::from_session(&session);
        ls.save(&tmp_state).unwrap();
        let loaded = LogoutState::load(&tmp_state).unwrap().unwrap();
        assert_eq!(loaded, ls);
        assert!(client.recover_previous_logout(&tmp_state).await);
        assert!(LogoutState::load(&tmp_state).unwrap().is_none());
    }

    #[tokio::test]
    async fn fatal_error_stops_failover_immediately() {
        const ALGO1: &str = "634D7C6F-581F-47CC-959C-D9265EDAB9B4";
        let secondary_hits = Arc::new(AtomicUsize::new(0));
        let sh = Arc::clone(&secondary_hits);

        let primary = spawn_mock(move |_m, path, body| async move {
            if path.starts_with("/ticket.cgi") && body.is_empty() {
                ("200 OK".into(), vec![], make_zsm(ALGO1))
            } else if path.starts_with("/ticket.cgi") {
                let c = Cipher::from_algo_id(ALGO1).unwrap();
                (
                    "200 OK".into(),
                    vec![],
                    c.encrypt("<response><ticket>T</ticket></response>")
                        .into_bytes(),
                )
            } else {
                (
                    "401 Unauthorized".into(),
                    vec![
                        ("Error-Code".into(), "140100".into()),
                        ("Sub-Error".into(), "13012000".into()),
                    ],
                    Vec::new(),
                )
            }
        })
        .await;

        let secondary = spawn_mock(move |_m, _p, _b| {
            let sh = Arc::clone(&sh);
            async move {
                sh.fetch_add(1, Ordering::SeqCst);
                ("200 OK".into(), vec![], Vec::new())
            }
        })
        .await;

        let portal = PortalParams {
            portal_url: String::new(),
            wlanuserip: "10.0.0.2".into(),
            wlanacip: "10.0.0.1".into(),
            school_id: String::new(),
            school_domain: String::new(),
            area: String::new(),
            discovered_servers: vec![],
        };

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let err = client
            .login_with_failover(&portal, "user1", "wrong", &[primary, secondary])
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::ServerRejected {
                kind: AuthErrorKind::Fatal,
                ..
            }
        ));
        assert_eq!(secondary_hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn xml_escape_malformed_and_html_redirect_helpers() {
        assert_eq!(
            escape_xml("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
        assert!(matches!(
            extract_xml_tag("<response><ticket>unclosed", "ticket"),
            Err(ProtocolError::InvalidXml(_))
        ));
        assert_eq!(
            extract_xml_tag(
                "<response><url><![CDATA[http://1.2.3.4:7001/keep.cgi]]></url></response>",
                "url"
            )
            .unwrap(),
            Some("http://1.2.3.4:7001/keep.cgi".into())
        );
        assert_eq!(
            extract_html_redirect(
                "<script>window.location.href = 'http://10.0.0.9/login';</script>"
            ),
            Some("http://10.0.0.9/login".into())
        );
        assert_eq!(
            extract_html_redirect(
                "<script>window.location.href = '/qs/index.jsp' + location.search;</script>"
            ),
            None
        );
        let cfg = extract_portal_econfig(
            "<!--//config.campus.js.chinatelecom.com\n<ticket-url><![CDATA[http://14.146.227.141:7001/ticket.cgi?wlanuserip=1.1.1.1&wlanacip=2.2.2.2]]></ticket-url>\n//config.campus.js.chinatelecom.com-->",
        );
        assert_eq!(cfg.cluster_servers, vec!["14.146.227.141:7001"]);
    }

    #[test]
    fn local_ipv4_toward_loopback() {
        assert_eq!(
            local_ipv4_toward(std::net::Ipv4Addr::LOCALHOST),
            Some(std::net::Ipv4Addr::LOCALHOST)
        );
    }

    #[tokio::test]
    async fn detect_portal_keeps_first_param_redirect_as_portal_url() {
        let base_holder = Arc::new(tokio::sync::OnceCell::<String>::new());
        let bh = Arc::clone(&base_holder);
        let base = spawn_mock(move |_m, path, _b| {
            let bh = Arc::clone(&bh);
            async move {
                let b = bh.get().unwrap();
                if path == "/probe" {
                    (
                        "302 Found".into(),
                        vec![(
                            "Location".into(),
                            format!("{b}/portal?wlanacip=10.0.0.1&wlanuserip=10.0.0.2"),
                        )],
                        Vec::new(),
                    )
                } else if path.starts_with("/portal") {
                    (
                        "302 Found".into(),
                        vec![(
                            "Location".into(),
                            format!(
                                "{b}/index.cgi?wlanacip=10.0.0.1&wlanuserip=10.0.0.2&portal_node=http://portal.example:10002"
                            ),
                        )],
                        Vec::new(),
                    )
                } else if path.starts_with("/index.cgi") {
                    let html = "<!--//config.campus.js.chinatelecom.com\n<ticket-url><![CDATA[http://14.146.227.141:7001/ticket.cgi?wlanacip=10.0.0.1&wlanuserip=10.0.0.2]]></ticket-url>\n<auth-url><![CDATA[http://14.146.227.141:7001/auth.cgi]]></auth-url>\n//config.campus.js.chinatelecom.com-->";
                    ("200 OK".into(), vec![], html.as_bytes().to_vec())
                } else {
                    ("404 Not Found".into(), vec![], Vec::new())
                }
            }
        })
        .await;
        base_holder.set(base.clone()).unwrap();

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let probe = format!("{base}/probe");
        let portal = client.detect_portal(&[&probe]).await.unwrap();
        assert_eq!(
            portal.portal_url,
            format!("{base}/portal?wlanacip=10.0.0.1&wlanuserip=10.0.0.2"),
            "portal_url must stay the first redirect target carrying wlanuserip/wlanacip"
        );
        assert_eq!(portal.discovered_servers, vec!["14.146.227.141:7001"]);
    }

    #[tokio::test]
    async fn probe_request_uses_title_case_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(std::sync::Mutex::new(String::new()));
        let cap = Arc::clone(&captured);
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            *cap.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
            let _ = stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\nhello world",
                )
                .await;
        });

        let client = StudentClient::new(Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let probe = format!("http://{addr}/generate_204");
        let _ = client.detect_portal(&[&probe]).await;

        let raw = captured.lock().unwrap().clone();
        assert!(
            raw.contains("\r\nHost: "),
            "probe must send title-case Host header, got: {raw}"
        );
        assert!(
            raw.contains("\r\nUser-Agent: "),
            "probe must send title-case User-Agent header, got: {raw}"
        );
    }
}
