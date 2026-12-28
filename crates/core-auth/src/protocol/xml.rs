use quick_xml::Reader;
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::Event;

use super::ProtocolError;

const ECONFIG_START: &str = "<!--//config.campus.js.chinatelecom.com";
const ECONFIG_END: &str = "//config.campus.js.chinatelecom.com-->";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PortalEConfig {
    pub ticket_url: Option<String>,
    pub auth_url: Option<String>,
    pub cluster_servers: Vec<String>,
}

/// Escape XML special characters (`& < > " '`) for outbound payloads.
pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn build_ticket_xml(
    user_agent: &str,
    client_id: &str,
    local_time: &str,
    host_name: &str,
    ipv4: &str,
    mac: &str,
    ostag: &str,
    gwip: &str,
) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<request>\n",
            "    <user-agent>{}</user-agent>\n",
            "    <client-id>{}</client-id>\n",
            "    <local-time>{}</local-time>\n",
            "    <host-name>{}</host-name>\n",
            "    <ipv4>{}</ipv4>\n",
            "    <ipv6></ipv6>\n",
            "    <mac>{}</mac>\n",
            "    <ostag>{}</ostag>\n",
            "    <gwip>{}</gwip>\n",
            "</request>\n",
        ),
        escape_xml(user_agent),
        escape_xml(client_id),
        escape_xml(local_time),
        escape_xml(host_name),
        escape_xml(ipv4),
        escape_xml(mac),
        escape_xml(ostag),
        escape_xml(gwip),
    )
}

pub fn build_login_xml(
    user_agent: &str,
    client_id: &str,
    ticket: &str,
    local_time: &str,
    userid: &str,
    passwd: &str,
) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<request>\n",
            "    <user-agent>{}</user-agent>\n",
            "    <client-id>{}</client-id>\n",
            "    <ticket>{}</ticket>\n",
            "    <local-time>{}</local-time>\n",
            "    <userid>{}</userid>\n",
            "    <passwd>{}</passwd>\n",
            "</request>\n",
        ),
        escape_xml(user_agent),
        escape_xml(client_id),
        escape_xml(ticket),
        escape_xml(local_time),
        escape_xml(userid),
        escape_xml(passwd),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_keep_or_term_xml(
    user_agent: &str,
    client_id: &str,
    local_time: &str,
    host_name: &str,
    ipv4: &str,
    ticket: &str,
    mac: &str,
    ostag: &str,
) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<request>\n",
            "    <user-agent>{}</user-agent>\n",
            "    <client-id>{}</client-id>\n",
            "    <local-time>{}</local-time>\n",
            "    <host-name>{}</host-name>\n",
            "    <ipv4>{}</ipv4>\n",
            "    <ticket>{}</ticket>\n",
            "    <ipv6></ipv6>\n",
            "    <mac>{}</mac>\n",
            "    <ostag>{}</ostag>\n",
            "</request>\n",
        ),
        escape_xml(user_agent),
        escape_xml(client_id),
        escape_xml(local_time),
        escape_xml(host_name),
        escape_xml(ipv4),
        escape_xml(ticket),
        escape_xml(mac),
        escape_xml(ostag),
    )
}

/// Extract text or CDATA content inside `<tag>...</tag>` using `quick-xml`.
pub fn extract_xml_tag(xml: &str, tag: &str) -> Result<Option<String>, ProtocolError> {
    let mut reader = Reader::from_str(xml);
    let mut inside = false;
    let mut found = false;
    let mut value = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if e.name().as_ref() == tag {
                    inside = true;
                    found = true;
                    value.clear();
                }
            }
            Ok(Event::End(e)) => {
                if inside && e.name().as_ref() == tag {
                    return Ok(if found && !value.is_empty() {
                        Some(value)
                    } else {
                        None
                    });
                }
            }
            Ok(Event::Text(e)) if inside => {
                value.push_str(&e.xml10_content());
            }
            Ok(Event::CData(e)) if inside => {
                value.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) if inside => {
                let raw = e.xml10_content();
                if let Some(ch) = e.resolve_char_ref().map_err(|err| {
                    ProtocolError::InvalidXml(format!("invalid char ref {raw}: {err}"))
                })? {
                    value.push(ch);
                } else if let Some(resolved) = resolve_xml_entity(&raw) {
                    value.push_str(resolved);
                } else {
                    return Err(ProtocolError::InvalidXml(format!(
                        "unknown XML entity &{raw};"
                    )));
                }
            }
            Ok(Event::Eof) => {
                if inside {
                    return Err(ProtocolError::InvalidXml(format!(
                        "unclosed XML tag <{tag}>"
                    )));
                }
                return Ok(None);
            }
            Ok(_) => {}
            Err(err) => return Err(ProtocolError::InvalidXml(err.to_string())),
        }
    }
}

/// Normalize a server URL or `host:port` into `host:port` (default port 7001).
pub fn normalize_auth_server(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.len() >= 8 && s[..8].eq_ignore_ascii_case("https://") {
        return None;
    }
    if s.len() >= 7 && s[..7].eq_ignore_ascii_case("http://") {
        s = &s[7..];
    }
    let first_slash = s.find('/');
    if let Some(sep) = s.find("://")
        && first_slash.is_none_or(|slash| sep < slash)
    {
        return None;
    }

    let auth_end = s.find(['/', '?', '#']).unwrap_or(s.len());
    let authority = s[..auth_end].trim_end();
    if authority.is_empty() || authority.len() >= 64 {
        return None;
    }
    if authority
        .bytes()
        .any(|b| b <= 0x20 || b == b'@' || b == b'\\')
    {
        return None;
    }

    let (host_raw, port) = if let Some(colon) = authority.find(':') {
        let rest = &authority[colon + 1..];
        if rest.is_empty() || rest.contains(':') || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port: u16 = rest.parse().ok()?;
        if port == 0 {
            return None;
        }
        (&authority[..colon], port)
    } else {
        (authority, 7001u16)
    };

    if host_raw.is_empty()
        || host_raw.len() > 55
        || host_raw.starts_with('.')
        || host_raw.starts_with('-')
        || host_raw.ends_with('.')
        || host_raw.ends_with('-')
        || host_raw.contains("..")
    {
        return None;
    }
    if !host_raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        || !host_raw.bytes().any(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }

    Some(format!("{}:{}", host_raw.to_ascii_lowercase(), port))
}

/// Extract EConfig block (`ticket-url`, `auth-url`, `<server-clusters>`) from portal HTML.
pub fn extract_portal_econfig(html: &str) -> PortalEConfig {
    let mut cfg = PortalEConfig::default();
    let Some(start_idx) = html.find(ECONFIG_START) else {
        return cfg;
    };
    let rest = &html[start_idx + ECONFIG_START.len()..];
    let Some(end_idx) = rest.find(ECONFIG_END) else {
        return cfg;
    };
    let block = &rest[..end_idx];

    if let Ok(Some(t)) = extract_xml_tag(block, "ticket-url") {
        cfg.ticket_url = Some(t);
    }
    if let Ok(Some(a)) = extract_xml_tag(block, "auth-url") {
        if let Some(norm) = normalize_auth_server(&a) {
            cfg.cluster_servers.push(norm);
        }
        cfg.auth_url = Some(a);
    }
    if let Some(t) = &cfg.ticket_url
        && let Some(norm) = normalize_auth_server(t)
        && !cfg.cluster_servers.contains(&norm)
    {
        cfg.cluster_servers.push(norm);
    }

    if let Some(c_start) = block.find("<server-clusters") {
        let after = &block[c_start..];
        let c_end = after
            .find("</server-clusters>")
            .or_else(|| after.find('>').map(|i| i + 1))
            .unwrap_or(0);
        let c_block = &after[..c_end];
        for tok in c_block.split([' ', '\t', '\r', '\n', ',', ';', '"', '\'', '<', '>']) {
            if tok.is_empty() {
                continue;
            }
            let cand = tok.split_once('=').map_or(tok, |(_, v)| v);
            if cand == "server-clusters" || cand == "/server-clusters" {
                continue;
            }
            if let Some(norm) = normalize_auth_server(cand)
                && !cfg.cluster_servers.contains(&norm)
            {
                cfg.cluster_servers.push(norm);
            }
        }
    }

    cfg
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

/// Extract `<meta http-equiv="refresh">` or common JS redirect target from HTML.
pub fn extract_html_redirect(html: &str) -> Option<String> {
    if html.contains("config.campus.js.chinatelecom.com") {
        return None;
    }

    // 1. <meta ... http-equiv="refresh" ... content="0;url=...">
    let mut cursor = html;
    while let Some(pos) = find_ascii_ci(cursor, "<meta") {
        let after = &cursor[pos..];
        let tag_end = after.find('>')?;
        let tag = &after[..=tag_end];
        if find_ascii_ci(tag, "refresh").is_some()
            && let Some(url_pos) = find_ascii_ci(tag, "url=")
        {
            let rest = tag[url_pos + 4..].trim_start_matches([' ', '\t', '\'', '"']);
            let end = rest
                .find(['\'', '"', '\r', '\n', '>', ' '])
                .unwrap_or(rest.len());
            let target = &rest[..end];
            if !target.is_empty() {
                return Some(target.to_string());
            }
        }
        cursor = &after[tag_end + 1..];
    }

    // 2. Common JS redirect patterns
    const JS_PATTERNS: &[&str] = &[
        "window.location.href",
        "top.location.href",
        "self.location.href",
        "window.location",
        "top.location",
        "self.location",
        "location.href",
        "location.replace",
        "location.assign",
    ];
    for pattern in JS_PATTERNS {
        if let Some(pos) = find_ascii_ci(html, pattern) {
            let rest = html[pos + pattern.len()..].trim_start_matches([' ', '\t', '=', '(']);
            let mut chars = rest.chars();
            let quote = match chars.next() {
                Some(q @ ('\'' | '"')) => q,
                _ => continue,
            };
            let after_quote = &rest[quote.len_utf8()..];
            if let Some(end) = after_quote.find(quote)
                && end > 0
            {
                let trailing =
                    after_quote[end + quote.len_utf8()..].trim_start_matches([' ', '\t']);
                if trailing.starts_with('+') {
                    continue;
                }
                return Some(after_quote[..end].to_string());
            }
        }
    }

    None
}
