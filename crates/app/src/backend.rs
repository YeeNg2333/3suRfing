//! Background Tokio runtime bridging `core-auth` and `ocr` to the GPUI frontend.

use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use core_auth::protocol::{
    ActiveSession, DEFAULT_AUTH_SERVERS, DEFAULT_PORTAL_IP, DEFAULT_PROBE_URLS, LogoutState,
    PortalParams, StudentClient, local_ipv4_toward,
};
use core_auth::teacher::{
    AuthMode, ResolvedAuthMode, TeacherClient, TeacherSession, resolve_auth_mode,
};
use core_auth::watchdog::{
    ConnectivityStatus, InitialSession, LoginFailure, SessionState, WatchdogConfig, WatchdogEvent,
    check_http_connectivity, run_watchdog_with_initial,
};
use ocr::CaptchaRecognizer;
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinHandle;

use crate::platform;

#[derive(Debug, Clone)]
pub struct ConnectRequest {
    pub username: String,
    pub password: String,
    pub auth_mode: AuthMode,
    pub esurfing_url: String,
    pub wlanacip: String,
    pub wlanuserip: String,
    pub enable_watchdog: bool,
}

#[derive(Debug)]
pub enum AppCommand {
    Connect(ConnectRequest),
    Disconnect,
    DetectPortal,
    ShutdownAndLogout(std_mpsc::Sender<()>),
}

#[derive(Debug, Clone)]
pub enum UiUpdate {
    StateChanged(SessionState),
    Log(String),
    PortalDetected(PortalParams),
    Quit,
}

pub struct BackendHandle {
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
}

impl BackendHandle {
    pub fn spawn() -> (Self, mpsc::UnboundedReceiver<UiUpdate>) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ui_tx, ui_rx) = mpsc::unbounded_channel();

        std::thread::Builder::new()
            .name("3surfing-runtime".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("tokio runtime");
                rt.block_on(backend_loop(cmd_rx, ui_tx));
            })
            .expect("spawn backend thread");

        (Self { cmd_tx }, ui_rx)
    }

    pub fn send(&self, cmd: AppCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn shutdown_and_logout(&self) {
        let (tx, rx) = std_mpsc::channel();
        if self.cmd_tx.send(AppCommand::ShutdownAndLogout(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(3));
        }
    }
}

enum ActiveKind {
    Student(Box<ActiveSession>),
    Teacher(TeacherSession),
}

struct SharedState {
    student: StudentClient,
    teacher: TeacherClient,
    ocr: Option<CaptchaRecognizer>,
    active: Option<ActiveKind>,
}

impl SharedState {
    fn log(tx: &mpsc::UnboundedSender<UiUpdate>, msg: impl Into<String>) {
        let _ = tx.send(UiUpdate::Log(msg.into()));
    }

    async fn logout_active(&mut self, ui_tx: &mpsc::UnboundedSender<UiUpdate>) {
        if let Some(session) = self.active.take() {
            let logout_state_path = platform::default_config_path()
                .parent()
                .map(|p| p.join("logout_state.json"));
            match session {
                ActiveKind::Student(s) => {
                    Self::log(ui_tx, "正在发送学生端下线请求...");
                    let _ =
                        tokio::time::timeout(Duration::from_secs(2), self.student.term(&s)).await;
                    if let Some(p) = logout_state_path {
                        LogoutState::clear(&p);
                    }
                }
                ActiveKind::Teacher(t) => {
                    Self::log(ui_tx, "正在发送教师端下线请求...");
                    let _ =
                        tokio::time::timeout(Duration::from_secs(2), self.teacher.logout(&t)).await;
                }
            }
        }
    }

    async fn do_login(
        &mut self,
        req: &ConnectRequest,
        ui_tx: &mpsc::UnboundedSender<UiUpdate>,
    ) -> Result<Option<Duration>, LoginFailure> {
        let username = req.username.trim().to_string();
        let mut esurfing_url = core_auth::teacher::normalize_portal_host(&req.esurfing_url);
        let mut wlanacip = req.wlanacip.trim().to_string();
        let mut wlanuserip = req.wlanuserip.trim().to_string();

        let mode = resolve_auth_mode(req.auth_mode, &username);
        match mode {
            ResolvedAuthMode::Student => {
                let mut portal = if !wlanuserip.is_empty() && !wlanacip.is_empty() {
                    PortalParams {
                        portal_url: esurfing_url.clone(),
                        wlanuserip: wlanuserip.clone(),
                        wlanacip: wlanacip.clone(),
                        school_id: String::new(),
                        school_domain: String::new(),
                        area: String::new(),
                        discovered_servers: Vec::new(),
                    }
                } else {
                    Self::log(ui_tx, "正在探测校园网认证门户...");
                    let detected = self
                        .student
                        .detect_portal_with_trace(&DEFAULT_PROBE_URLS, |msg| {
                            Self::log(ui_tx, msg);
                        })
                        .await
                        .map_err(|e| LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Transient,
                            message: e.to_string(),
                        })?;
                    let _ = ui_tx.send(UiUpdate::PortalDetected(detected.clone()));
                    detected
                };
                if !wlanuserip.is_empty() {
                    portal.wlanuserip = wlanuserip;
                }

                let servers: Vec<String> = if portal.discovered_servers.is_empty() {
                    DEFAULT_AUTH_SERVERS
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect()
                } else {
                    portal.discovered_servers.clone()
                };

                Self::log(
                    ui_tx,
                    format!("学生端登录中（IP: {}）...", portal.wlanuserip),
                );
                let session = self
                    .student
                    .login_with_failover(&portal, &username, &req.password, &servers)
                    .await
                    .map_err(|e| match e {
                        core_auth::protocol::ProtocolError::ServerRejected {
                            kind,
                            message,
                            ..
                        } => LoginFailure { kind, message },
                        other => LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Transient,
                            message: other.to_string(),
                        },
                    })?;

                if let Some(dir) = platform::default_config_path().parent() {
                    let _ =
                        LogoutState::from_session(&session).save(&dir.join("logout_state.json"));
                }

                let hb = Duration::from_secs(session.keep_retry_secs.max(30));
                Self::log(
                    ui_tx,
                    format!(
                        "学生端登录成功，服务器 {}，心跳间隔 {} 秒",
                        session.server_base,
                        hb.as_secs()
                    ),
                );
                self.active = Some(ActiveKind::Student(Box::new(session)));
                Ok(Some(hb))
            }
            ResolvedAuthMode::Teacher => {
                if esurfing_url.is_empty() || wlanacip.is_empty() || wlanuserip.is_empty() {
                    Self::log(ui_tx, "教师端缺少门户参数，正在自动探测校园网门户...");
                    let detected = self
                        .student
                        .detect_portal_with_trace(&DEFAULT_PROBE_URLS, |msg| {
                            Self::log(ui_tx, msg);
                        })
                        .await
                        .map_err(|e| LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Transient,
                            message: e.to_string(),
                        })?;
                    let _ = ui_tx.send(UiUpdate::PortalDetected(detected.clone()));
                    if esurfing_url.is_empty() {
                        let host = core_auth::teacher::normalize_portal_host(&detected.portal_url);
                        esurfing_url = if host.is_empty() {
                            "enet.10000.gd.cn:10001".to_string()
                        } else {
                            host
                        };
                    }
                    if wlanacip.is_empty() {
                        wlanacip = detected.wlanacip;
                    }
                    if wlanuserip.is_empty() {
                        wlanuserip = detected.wlanuserip;
                    }
                }

                if self.ocr.is_none() {
                    Self::log(ui_tx, "首次初始化离线验证码模型...");
                    let recognizer = tokio::task::spawn_blocking(CaptchaRecognizer::new)
                        .await
                        .map_err(|e| LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Fatal,
                            message: e.to_string(),
                        })?
                        .map_err(|e| LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Fatal,
                            message: e.to_string(),
                        })?;
                    self.ocr = Some(recognizer);
                }

                let target_ip = esurfing_url
                    .split(':')
                    .next()
                    .and_then(|h| h.parse::<std::net::Ipv4Addr>().ok())
                    .unwrap_or(DEFAULT_PORTAL_IP);
                let local_ip = local_ipv4_toward(target_ip);
                Self::log(
                    ui_tx,
                    format!("本机出口 IP: {local_ip:?}，配置的用户 IP: {wlanuserip}"),
                );
                if let Some(ip) = local_ip
                    && ip.to_string() != wlanuserip
                {
                    Self::log(
                        ui_tx,
                        "⚠ 配置的用户 IP 与本机出口 IP 不一致，若登录失败将自动改用本机 IP 重试",
                    );
                }

                const MAX_CAPTCHA_ATTEMPTS: usize = 3;
                let mut attempt: usize = 0;
                let mut swapped_ip = false;
                loop {
                    attempt += 1;
                    self.teacher.reset_session();
                    Self::log(
                        ui_tx,
                        format!(
                            "教师端获取验证码中 (portal={esurfing_url}, acip={wlanacip}, userip={wlanuserip})..."
                        ),
                    );
                    let img = self
                        .teacher
                        .fetch_captcha(&esurfing_url, &wlanacip, &wlanuserip)
                        .await
                        .map_err(|e| LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Transient,
                            message: e.to_string(),
                        })?;

                    let captcha = {
                        let ocr = self.ocr.as_ref().expect("ocr initialized");
                        ocr.recognize(&img).map_err(|e| LoginFailure {
                            kind: core_auth::protocol::AuthErrorKind::Transient,
                            message: format!("验证码识别失败: {e}"),
                        })?
                    };
                    Self::log(ui_tx, format!("离线识别验证码：{captcha}"));
                    if captcha.chars().count() < 4 && attempt < MAX_CAPTCHA_ATTEMPTS {
                        Self::log(
                            ui_tx,
                            format!(
                                "离线识别验证码位数异常 ({captcha})，正在重试 ({attempt}/{MAX_CAPTCHA_ATTEMPTS})..."
                            ),
                        );
                        continue;
                    }

                    match self
                        .teacher
                        .login(
                            &esurfing_url,
                            &wlanacip,
                            &wlanuserip,
                            &username,
                            &req.password,
                            &captcha,
                        )
                        .await
                    {
                        Ok(session) => {
                            if swapped_ip {
                                let _ = ui_tx.send(UiUpdate::PortalDetected(PortalParams {
                                    portal_url: esurfing_url.clone(),
                                    wlanuserip: wlanuserip.clone(),
                                    wlanacip: wlanacip.clone(),
                                    school_id: String::new(),
                                    school_domain: String::new(),
                                    area: String::new(),
                                    discovered_servers: vec![],
                                }));
                            }
                            Self::log(ui_tx, "教师端登录成功");
                            self.active = Some(ActiveKind::Teacher(session));
                            return Ok(None);
                        }
                        Err(core_auth::teacher::TeacherError::Rejected { code, info }) => {
                            if (code == "11063000" || info.contains("验证码"))
                                && attempt < MAX_CAPTCHA_ATTEMPTS
                            {
                                Self::log(
                                    ui_tx,
                                    format!(
                                        "验证码校验未通过 ({code}: {info})，重新获取验证码 ({attempt}/{MAX_CAPTCHA_ATTEMPTS})..."
                                    ),
                                );
                                continue;
                            }
                            if code == "11010000"
                                && !swapped_ip
                                && let Some(ip) = local_ip
                                && ip.to_string() != wlanuserip
                            {
                                Self::log(ui_tx, format!("11010000：改用本机出口 IP {ip} 重试..."));
                                wlanuserip = ip.to_string();
                                swapped_ip = true;
                                continue;
                            }
                            if code == "11010000" {
                                return Err(LoginFailure {
                                    kind: core_auth::protocol::AuthErrorKind::Transient,
                                    message: format!(
                                        "{code}: {info}（BRAS 无该 IP 的待认证会话：请确认本机未通过其他客户端/设备登录、未开启代理/VPN，且用户 IP 为本机校园网 IP {local_ip:?}）"
                                    ),
                                });
                            }
                            let kind = if info.contains("密码")
                                || info.contains("不存在")
                                || info.contains("过于频繁")
                            {
                                core_auth::protocol::AuthErrorKind::Fatal
                            } else {
                                core_auth::protocol::AuthErrorKind::Transient
                            };
                            return Err(LoginFailure {
                                kind,
                                message: format!("{code}: {info}"),
                            });
                        }
                        Err(other) => {
                            return Err(LoginFailure {
                                kind: core_auth::protocol::AuthErrorKind::Transient,
                                message: other.to_string(),
                            });
                        }
                    }
                }
            }
        }
    }
}

struct BackendWatchdogAdapter {
    shared: std::sync::Arc<Mutex<SharedState>>,
    probe_client: reqwest::Client,
    req: ConnectRequest,
    ui_tx: mpsc::UnboundedSender<UiUpdate>,
}

impl core_auth::watchdog::AuthBackend for BackendWatchdogAdapter {
    async fn check_connectivity(&self) -> ConnectivityStatus {
        check_http_connectivity(
            &self.probe_client,
            core_auth::watchdog::DEFAULT_CONNECTIVITY_PROBES,
        )
        .await
    }

    async fn login(&self) -> Result<Option<Duration>, LoginFailure> {
        let mut s = self.shared.lock().await;
        s.do_login(&self.req, &self.ui_tx).await
    }

    async fn heartbeat(&self) -> Result<Duration, LoginFailure> {
        let mut s = self.shared.lock().await;
        let Some(ActiveKind::Student(mut session)) = s.active.take() else {
            return Ok(Duration::from_secs(60));
        };
        let res = s.student.heartbeat(&mut session).await;
        s.active = Some(ActiveKind::Student(session));
        match res {
            Ok(secs) => Ok(Duration::from_secs(secs.max(30))),
            Err(core_auth::protocol::ProtocolError::ServerRejected { kind, message, .. }) => {
                Err(LoginFailure { kind, message })
            }
            Err(other) => Err(LoginFailure {
                kind: core_auth::protocol::AuthErrorKind::Transient,
                message: other.to_string(),
            }),
        }
    }

    async fn logout(&self) {
        let mut s = self.shared.lock().await;
        s.logout_active(&self.ui_tx).await;
    }
}

async fn stop_watchdog(
    shutdown_tx: &mut Option<watch::Sender<bool>>,
    handle: &mut Option<JoinHandle<()>>,
) {
    if let Some(tx) = shutdown_tx.take() {
        let _ = tx.send(true);
    }
    if let Some(h) = handle.take() {
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
    }
}

async fn backend_loop(
    mut cmd_rx: mpsc::UnboundedReceiver<AppCommand>,
    ui_tx: mpsc::UnboundedSender<UiUpdate>,
) {
    let student = StudentClient::new(Duration::from_secs(5), Duration::from_secs(10))
        .expect("student client");
    let teacher = TeacherClient::new(Duration::from_secs(10)).expect("teacher client");
    let probe_client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .http1_title_case_headers()
        .timeout(Duration::from_secs(4))
        .build()
        .expect("probe client");

    // Attempt crash-recovery logout from previous run if state exists.
    if let Some(dir) = platform::default_config_path().parent() {
        let state_path = dir.join("logout_state.json");
        if student.recover_previous_logout(&state_path).await {
            SharedState::log(&ui_tx, "已自动补发上次未完成的下线请求");
        }
    }

    let shared = std::sync::Arc::new(Mutex::new(SharedState {
        student,
        teacher,
        ocr: None,
        active: None,
    }));

    let mut wd_shutdown_tx: Option<watch::Sender<bool>> = None;
    let mut wd_handle: Option<JoinHandle<()>> = None;

    #[cfg(unix)]
    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();

    #[cfg(windows)]
    let mut win_ctrl_c = tokio::signal::windows::ctrl_c().ok();
    #[cfg(windows)]
    let mut win_ctrl_close = tokio::signal::windows::ctrl_close().ok();
    #[cfg(windows)]
    let mut win_ctrl_shutdown = tokio::signal::windows::ctrl_shutdown().ok();
    #[cfg(windows)]
    let mut win_ctrl_logoff = tokio::signal::windows::ctrl_logoff().ok();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else {
                    break;
                };
                match cmd {
                    AppCommand::Connect(req) => {
                        stop_watchdog(&mut wd_shutdown_tx, &mut wd_handle).await;
                        if req.username.is_empty() || req.password.is_empty() {
                            SharedState::log(&ui_tx, "请输入账号和密码后再登录");
                            continue;
                        }
                        let _ = ui_tx.send(UiUpdate::StateChanged(SessionState::Connecting));
                        let login_res = {
                            let mut s = shared.lock().await;
                            s.do_login(&req, &ui_tx).await
                        };
                        match login_res {
                            Ok(hb_interval) => {
                                let _ = ui_tx.send(UiUpdate::StateChanged(SessionState::Connected));
                                if req.enable_watchdog {
                                    let (stx, srx) = watch::channel(false);
                                    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
                                    let ui_fwd = ui_tx.clone();
                                    tokio::spawn(async move {
                                        while let Some(ev) = ev_rx.recv().await {
                                            match ev {
                                                WatchdogEvent::StateChanged(st) => {
                                                    let _ = ui_fwd.send(UiUpdate::StateChanged(st));
                                                }
                                                WatchdogEvent::Log(msg) => {
                                                    let _ = ui_fwd.send(UiUpdate::Log(format!("[看门狗] {msg}")));
                                                }
                                            }
                                        }
                                    });
                                    let adapter = BackendWatchdogAdapter {
                                        shared: std::sync::Arc::clone(&shared),
                                        probe_client: probe_client.clone(),
                                        req,
                                        ui_tx: ui_tx.clone(),
                                    };
                                    wd_shutdown_tx = Some(stx);
                                    wd_handle = Some(tokio::spawn(async move {
                                        run_watchdog_with_initial(
                                            &adapter,
                                            WatchdogConfig::default(),
                                            InitialSession::Connected {
                                                heartbeat_interval: hb_interval,
                                            },
                                            ev_tx,
                                            srx,
                                        )
                                        .await;
                                    }));
                                }
                            }
                            Err(fail) => {
                                SharedState::log(&ui_tx, format!("登录失败：{}", fail.message));
                                let _ = ui_tx.send(UiUpdate::StateChanged(SessionState::FatalError(fail.message)));
                            }
                        }
                    }
                    AppCommand::Disconnect => {
                        stop_watchdog(&mut wd_shutdown_tx, &mut wd_handle).await;
                        shared.lock().await.logout_active(&ui_tx).await;
                        let _ = ui_tx.send(UiUpdate::StateChanged(SessionState::Disconnected));
                        SharedState::log(&ui_tx, "已断开连接");
                    }
                    AppCommand::DetectPortal => {
                        SharedState::log(&ui_tx, "正在探测校园网门户参数...");
                        let ui_tx_trace = ui_tx.clone();
                        let res = {
                            let s = shared.lock().await;
                            s.student
                                .detect_portal_with_trace(&DEFAULT_PROBE_URLS, move |msg| {
                                    SharedState::log(&ui_tx_trace, msg);
                                })
                                .await
                        };
                        match res {
                            Ok(portal) => {
                                SharedState::log(
                                    &ui_tx,
                                    format!(
                                        "探测成功：userip={} acip={} portal_url={}",
                                        portal.wlanuserip, portal.wlanacip, portal.portal_url
                                    ),
                                );
                                let _ = ui_tx.send(UiUpdate::PortalDetected(portal));
                            }
                            Err(e) => {
                                SharedState::log(&ui_tx, format!("门户探测失败：{e}"));
                            }
                        }
                    }
                    AppCommand::ShutdownAndLogout(done_tx) => {
                        stop_watchdog(&mut wd_shutdown_tx, &mut wd_handle).await;
                        shared.lock().await.logout_active(&ui_tx).await;
                        let _ = done_tx.send(());
                        break;
                    }
                }
            }
            _ = async {
                #[cfg(unix)]
                if let Some(sig) = &mut sigterm {
                    sig.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
                #[cfg(windows)]
                {
                    macro_rules! recv_opt {
                        ($sig:expr) => {
                            async {
                                if let Some(sig) = &mut $sig {
                                    sig.recv().await;
                                } else {
                                    std::future::pending::<()>().await;
                                }
                            }
                        };
                    }

                    tokio::select! {
                        _ = recv_opt!(win_ctrl_c) => {}
                        _ = recv_opt!(win_ctrl_close) => {}
                        _ = recv_opt!(win_ctrl_shutdown) => {}
                        _ = recv_opt!(win_ctrl_logoff) => {}
                    }
                }
                #[cfg(not(any(unix, windows)))]
                std::future::pending::<()>().await;
            } => {
                stop_watchdog(&mut wd_shutdown_tx, &mut wd_handle).await;
                shared.lock().await.logout_active(&ui_tx).await;
                let _ = ui_tx.send(UiUpdate::Quit);
                break;
            }
        }
    }
}
