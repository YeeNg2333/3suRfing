//! Teacher / Web Portal AJAX authentication (`InterKnot_Auth` `Login_Thread.py`).

use std::time::Duration;

use regex::Regex;
use reqwest::header::{CONTENT_TYPE, COOKIE, ORIGIN, REFERER, USER_AGENT};
use reqwest::redirect::Policy;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use serde::Deserialize;
use thiserror::Error;

const TEACHER_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

const RSA_PUBLIC_KEY_PEM: &str = "\
-----BEGIN PUBLIC KEY-----
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQCyhncn4Z4RY8wITqV7n6hAapEM
ZwNBP6fflsGs3Ke5g6Ji4AWvNflIXZLNTGIuykoU1v2Bitylyuc9nSKLTvBdcytB
+4X4CvV4oVDr2aLrXs7LhTNyykcxyhyGhokph0Cb4yR/mybK6OeH2ME1/AZS7AZ4
pe2gw9lcwXQVF8DJwwIDAQAB
-----END PUBLIC KEY-----";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    Auto,
    Student,
    Teacher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedAuthMode {
    Student,
    Teacher,
}

pub fn resolve_auth_mode(mode: AuthMode, username: &str) -> ResolvedAuthMode {
    match mode {
        AuthMode::Student => ResolvedAuthMode::Student,
        AuthMode::Teacher => ResolvedAuthMode::Teacher,
        AuthMode::Auto => {
            if username.starts_with('t') {
                ResolvedAuthMode::Teacher
            } else {
                ResolvedAuthMode::Student
            }
        }
    }
}

#[derive(Debug, Error)]
pub enum TeacherError {
    #[error("RSA public key error: {0}")]
    InvalidKey(String),
    #[error("login payload too long for RSA PKCS#1 v1.5 ({actual} > {max} bytes)")]
    PayloadTooLong { actual: usize, max: usize },
    #[error("RSA encryption failed: {0}")]
    Encrypt(String),
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("captcha URL not found on portal page")]
    CaptchaNotFound,
    #[error("unexpected HTTP status: {0}")]
    UnexpectedStatus(u16),
    #[error("login rejected ({code}): {info}")]
    Rejected { code: String, info: String },
    #[error("missing signature cookie after login")]
    MissingSignatureCookie,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherSession {
    pub esurfing_url: String,
    pub wlanacip: String,
    pub wlanuserip: String,
    pub username: String,
    pub signature: String,
}

#[derive(Debug, Deserialize)]
struct AjaxResponse {
    #[serde(rename = "resultCode")]
    result_code: String,
    #[serde(rename = "resultInfo", default)]
    result_info: String,
}

/// Encrypt compact JSON `{"userName":...,"password":...,"rand":...}` using RSA PKCS#1 v1.5.
pub fn encrypt_login_payload(
    username: &str,
    password: &str,
    captcha: &str,
) -> Result<String, TeacherError> {
    let pub_key = RsaPublicKey::from_public_key_pem(RSA_PUBLIC_KEY_PEM)
        .map_err(|e| TeacherError::InvalidKey(e.to_string()))?;

    let payload = serde_json::json!({
        "userName": username,
        "password": password,
        "rand": captcha,
    })
    .to_string();

    let max_len = pub_key.size().saturating_sub(11);
    if payload.len() > max_len {
        return Err(TeacherError::PayloadTooLong {
            actual: payload.len(),
            max: max_len,
        });
    }

    let mut rng = rand::thread_rng();
    let encrypted = pub_key
        .encrypt(&mut rng, Pkcs1v15Encrypt, payload.as_bytes())
        .map_err(|e| TeacherError::Encrypt(e.to_string()))?;
    Ok(hex::encode(encrypted))
}

#[derive(Debug, Clone)]
pub struct TeacherClient {
    http: reqwest::Client,
}

impl TeacherClient {
    pub fn new(timeout: Duration) -> Result<Self, TeacherError> {
        let http = reqwest::Client::builder()
            .cookie_store(true)
            .no_proxy()
            .redirect(Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|e| TeacherError::Http(e.to_string()))?;
        Ok(Self { http })
    }

    /// Fetch the login page in the cookie session, extract the captcha path, and download image bytes.
    pub async fn fetch_captcha(
        &self,
        esurfing_url: &str,
        wlanacip: &str,
        wlanuserip: &str,
    ) -> Result<Vec<u8>, TeacherError> {
        let host = esurfing_url
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_end_matches('/');
        let page_url =
            format!("http://{host}/qs/index_gz.jsp?wlanacip={wlanacip}&wlanuserip={wlanuserip}");
        let page_html = self
            .http
            .get(&page_url)
            .header(ORIGIN, format!("http://{host}"))
            .header(USER_AGENT, TEACHER_USER_AGENT)
            .send()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?
            .text()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?;

        let re = Regex::new(r"/common/image_code\.jsp\?time=\d+").expect("valid regex");
        let mat = re.find(&page_html).ok_or(TeacherError::CaptchaNotFound)?;
        let img_url = format!("http://{host}{}", mat.as_str());

        let resp = self
            .http
            .get(&img_url)
            .header(USER_AGENT, TEACHER_USER_AGENT)
            .send()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(TeacherError::UnexpectedStatus(status));
        }
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| TeacherError::Http(e.to_string()))
    }

    /// Submit RSA-encrypted teacher credentials to `/ajax/login`.
    pub async fn login(
        &self,
        esurfing_url: &str,
        wlanacip: &str,
        wlanuserip: &str,
        username: &str,
        password: &str,
        captcha: &str,
    ) -> Result<TeacherSession, TeacherError> {
        let host = esurfing_url
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_end_matches('/');
        let login_key = encrypt_login_payload(username, password, captcha)?;
        let login_url = format!("http://{host}/ajax/login");
        let referer =
            format!("http://{host}/qs/index_gz.jsp?wlanacip={wlanacip}&wlanuserip={wlanuserip}");
        let form = format!("loginKey={login_key}&wlanuserip={wlanuserip}&wlanacip={wlanacip}");

        let resp = self
            .http
            .post(&login_url)
            .header(ORIGIN, format!("http://{host}"))
            .header(REFERER, referer)
            .header(USER_AGENT, TEACHER_USER_AGENT)
            .header(
                CONTENT_TYPE,
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(form)
            .send()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?;

        let status = resp.status().as_u16();
        if status != 200 {
            return Err(TeacherError::UnexpectedStatus(status));
        }

        let signature = resp
            .cookies()
            .find(|c| c.name() == "signature")
            .map(|c| c.value().to_string());

        let parsed: AjaxResponse = resp
            .json()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?;

        if parsed.result_code != "0" && parsed.result_code != "13002000" {
            return Err(TeacherError::Rejected {
                code: parsed.result_code,
                info: parsed.result_info,
            });
        }

        let signature = signature.ok_or(TeacherError::MissingSignatureCookie)?;
        Ok(TeacherSession {
            esurfing_url: host.to_string(),
            wlanacip: wlanacip.to_string(),
            wlanuserip: wlanuserip.to_string(),
            username: username.to_string(),
            signature,
        })
    }

    /// Log out a teacher session via `/ajax/logout` using the session `signature` cookie.
    pub async fn logout(&self, session: &TeacherSession) -> Result<(), TeacherError> {
        let logout_url = format!("http://{}/ajax/logout", session.esurfing_url);
        let cookie = format!(
            "signature={}; loginUser={}",
            session.signature, session.username
        );
        let body = format!(
            "wlanuserip={}&wlanacip={}",
            session.wlanuserip, session.wlanacip
        );

        let resp = self
            .http
            .post(&logout_url)
            .header(USER_AGENT, TEACHER_USER_AGENT)
            .header(COOKIE, cookie)
            .header(
                CONTENT_TYPE,
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(body)
            .send()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?;

        let status = resp.status().as_u16();
        if status != 200 {
            return Err(TeacherError::UnexpectedStatus(status));
        }

        let parsed: AjaxResponse = resp
            .json()
            .await
            .map_err(|e| TeacherError::Http(e.to_string()))?;
        if parsed.result_code == "0" || parsed.result_code == "13002000" {
            Ok(())
        } else {
            Err(TeacherError::Rejected {
                code: parsed.result_code,
                info: parsed.result_info,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_teacher_mock(
        login_code: &'static str,
        saw_logout_cookie: Arc<AtomicBool>,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let saw = Arc::clone(&saw_logout_cookie);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("");

                    let (status, headers, body): (&str, Vec<String>, Vec<u8>) = if path
                        .starts_with("/qs/index_gz.jsp")
                    {
                        (
                            "200 OK",
                            vec!["Set-Cookie: JSESSIONID=abc; Path=/".into()],
                            b"<img src='/common/image_code.jsp?time=123456'>".to_vec(),
                        )
                    } else if path.starts_with("/common/image_code.jsp") {
                        ("200 OK", vec![], b"FAKEPNG".to_vec())
                    } else if path == "/ajax/login" {
                        let body =
                            format!("{{\"resultCode\":\"{login_code}\",\"resultInfo\":\"test\"}}");
                        (
                            "200 OK",
                            vec!["Set-Cookie: signature=sig999; Path=/".into()],
                            body.into_bytes(),
                        )
                    } else if path == "/ajax/logout" {
                        let has_cookie = req.lines().any(|l| {
                            l.to_ascii_lowercase().starts_with("cookie:")
                                && l.contains("signature=sig999")
                                && l.contains("loginUser=t1001")
                        });
                        saw.store(has_cookie, Ordering::SeqCst);
                        (
                            "200 OK",
                            vec![],
                            b"{\"resultCode\":\"0\",\"resultInfo\":\"ok\"}".to_vec(),
                        )
                    } else {
                        ("404 Not Found", vec![], Vec::new())
                    };

                    let mut resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        body.len()
                    );
                    for h in headers {
                        resp.push_str(&format!("{h}\r\n"));
                    }
                    resp.push_str("\r\n");
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });
        addr.to_string()
    }

    #[test]
    fn mode_resolution_and_rsa_overflow() {
        assert_eq!(
            resolve_auth_mode(AuthMode::Auto, "t12345"),
            ResolvedAuthMode::Teacher
        );
        assert_eq!(
            resolve_auth_mode(AuthMode::Auto, "2024001"),
            ResolvedAuthMode::Student
        );
        assert_eq!(
            resolve_auth_mode(AuthMode::Teacher, "2024001"),
            ResolvedAuthMode::Teacher
        );
        assert_eq!(
            resolve_auth_mode(AuthMode::Student, "t12345"),
            ResolvedAuthMode::Student
        );

        let ct = encrypt_login_payload("t1001", "secret", "ab12").unwrap();
        assert_eq!(ct.len(), 256); // 1024-bit RSA -> 128 bytes -> 256 hex chars

        let huge_pwd = "x".repeat(200);
        assert!(matches!(
            encrypt_login_payload("t1001", &huge_pwd, "ab12"),
            Err(TeacherError::PayloadTooLong { .. })
        ));
    }

    #[tokio::test]
    async fn teacher_login_success_codes_and_logout_cookie() {
        for code in ["0", "13002000"] {
            let saw_cookie = Arc::new(AtomicBool::new(false));
            let host = spawn_teacher_mock(code, Arc::clone(&saw_cookie)).await;
            let client = TeacherClient::new(Duration::from_secs(2)).unwrap();

            let img = client
                .fetch_captcha(&host, "10.0.0.1", "10.0.0.2")
                .await
                .unwrap();
            assert_eq!(img, b"FAKEPNG");

            let session = client
                .login(&host, "10.0.0.1", "10.0.0.2", "t1001", "secret", "ab12")
                .await
                .unwrap();
            assert_eq!(session.signature, "sig999");

            client.logout(&session).await.unwrap();
            assert!(saw_cookie.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn teacher_captcha_rejection() {
        let saw_cookie = Arc::new(AtomicBool::new(false));
        let host = spawn_teacher_mock("13001000", saw_cookie).await;
        let client = TeacherClient::new(Duration::from_secs(2)).unwrap();
        let err = client
            .login(&host, "10.0.0.1", "10.0.0.2", "t1001", "secret", "0000")
            .await
            .unwrap_err();
        assert!(matches!(err, TeacherError::Rejected { .. }));
    }
}
