use std::time::Duration;

use core_auth::protocol::{DEFAULT_AUTH_SERVERS, DEFAULT_PROBE_URLS, PortalParams, StudentClient};
use core_auth::teacher::{AuthMode, ResolvedAuthMode, TeacherClient, resolve_auth_mode};

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 || args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Usage: cli_smoke --user <USER> --pass <PASS> [--mode auto|student|teacher] [--ip <USER_IP>] [--acip <AC_IP>] [--portal <HOST:PORT>] [--captcha <CODE>]"
        );
        return;
    }

    let user = arg_value(&args, "--user").expect("--user required");
    let pass = arg_value(&args, "--pass").expect("--pass required");
    let mode = match arg_value(&args, "--mode").as_deref() {
        Some("student") => AuthMode::Student,
        Some("teacher") => AuthMode::Teacher,
        _ => AuthMode::Auto,
    };

    match resolve_auth_mode(mode, &user) {
        ResolvedAuthMode::Student => {
            let client = StudentClient::new(Duration::from_secs(5), Duration::from_secs(10))
                .expect("student client");
            let mut portal = match (arg_value(&args, "--ip"), arg_value(&args, "--acip")) {
                (Some(ip), Some(acip)) => PortalParams {
                    portal_url: String::new(),
                    wlanuserip: ip,
                    wlanacip: acip,
                    school_id: String::new(),
                    school_domain: String::new(),
                    area: String::new(),
                    discovered_servers: Vec::new(),
                },
                _ => client
                    .detect_portal(&DEFAULT_PROBE_URLS)
                    .await
                    .expect("detect portal"),
            };
            if let Some(ip) = arg_value(&args, "--ip") {
                portal.wlanuserip = ip;
            }
            let servers: Vec<String> = if portal.discovered_servers.is_empty() {
                DEFAULT_AUTH_SERVERS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect()
            } else {
                portal.discovered_servers.clone()
            };
            let session = client
                .login_with_failover(&portal, &user, &pass, &servers)
                .await
                .expect("student login");
            println!(
                "Student login OK via {} (ticket={})",
                session.server_base, session.ticket
            );
            let _ = client.term(&session).await;
        }
        ResolvedAuthMode::Teacher => {
            let portal_host = arg_value(&args, "--portal").expect("--portal required for teacher");
            let ip = arg_value(&args, "--ip").expect("--ip required for teacher");
            let acip = arg_value(&args, "--acip").expect("--acip required for teacher");
            let captcha = arg_value(&args, "--captcha").expect("--captcha required for teacher");
            let client = TeacherClient::new(Duration::from_secs(10)).expect("teacher client");
            let session = client
                .login(&portal_host, &acip, &ip, &user, &pass, &captcha)
                .await
                .expect("teacher login");
            println!(
                "Teacher login OK (signature={} chars)",
                session.signature.len()
            );
            let _ = client.logout(&session).await;
        }
    }
}
