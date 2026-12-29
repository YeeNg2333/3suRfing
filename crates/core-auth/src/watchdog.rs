//! Single-account session supervisor and network watchdog.

use std::collections::VecDeque;
use std::future::Future;
use std::time::{Duration, Instant};

use reqwest::header::USER_AGENT;
use tokio::sync::{mpsc, watch};

use crate::protocol::AuthErrorKind;

pub const DEFAULT_CONNECTIVITY_PROBES: &[(&str, u16, &str)] = &[
    (
        "http://www.msftconnecttest.com/connecttest.txt",
        200,
        "HEAD",
    ),
    (
        "http://connectivitycheck.gstatic.com/generate_204",
        204,
        "GET",
    ),
    ("http://www.google.cn/generate_204", 204, "GET"),
    ("http://captive.apple.com/hotspot-detect.html", 200, "HEAD"),
    ("http://connect.rom.miui.com/generate_204", 204, "GET"),
    ("http://wifi.vivo.com.cn/generate_204", 204, "GET"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    Disconnected,
    Connecting,
    Connected,
    Cooldown { seconds: u64 },
    FatalError(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchdogEvent {
    StateChanged(SessionState),
    Log(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectivityStatus {
    Online,
    NeedsAuth,
    NetworkError,
}

#[derive(Debug, Clone)]
pub struct WatchdogConfig {
    pub check_interval: Duration,
    pub double_302_threshold: u8,
    pub rate_limit_window: Duration,
    pub rate_limit_max_logins: usize,
    pub rate_limit_cooldown: Duration,
    pub backoff_schedule: Vec<Duration>,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            check_interval: Duration::from_secs(3),
            double_302_threshold: 2,
            rate_limit_window: Duration::from_secs(60),
            rate_limit_max_logins: 2,
            rate_limit_cooldown: Duration::from_secs(35 * 60),
            backoff_schedule: vec![
                Duration::from_secs(60),
                Duration::from_secs(3 * 60),
                Duration::from_secs(5 * 60),
                Duration::from_secs(10 * 60),
                Duration::from_secs(20 * 60),
                Duration::from_secs(35 * 60),
            ],
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoginFailure {
    pub kind: AuthErrorKind,
    pub message: String,
}

/// Abstract authentication lifecycle backend driven by the watchdog loop.
pub trait AuthBackend: Send + Sync {
    fn check_connectivity(&self) -> impl Future<Output = ConnectivityStatus> + Send;
    fn login(&self) -> impl Future<Output = Result<Option<Duration>, LoginFailure>> + Send;
    fn heartbeat(&self) -> impl Future<Output = Result<Duration, LoginFailure>> + Send;
    fn logout(&self) -> impl Future<Output = ()> + Send;
}

/// Probe public HTTP connectivity endpoints without proxy or redirect following.
pub async fn check_http_connectivity(
    client: &reqwest::Client,
    probe_urls: &[(&str, u16, &str)],
) -> ConnectivityStatus {
    const UA: &str =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/130.0.0.0";
    let mut saw_redirect = false;

    for &(url, expected_status, method) in probe_urls {
        let req = if method.eq_ignore_ascii_case("HEAD") {
            client.head(url)
        } else {
            client.get(url)
        };
        let Ok(resp) = req.header(USER_AGENT, UA).send().await else {
            continue;
        };
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            saw_redirect = true;
            continue;
        }
        if status == expected_status {
            return ConnectivityStatus::Online;
        }
    }

    if saw_redirect {
        ConnectivityStatus::NeedsAuth
    } else {
        ConnectivityStatus::NetworkError
    }
}

fn emit_state(tx: &mpsc::UnboundedSender<WatchdogEvent>, state: SessionState) {
    let _ = tx.send(WatchdogEvent::StateChanged(state));
}

fn emit_log(tx: &mpsc::UnboundedSender<WatchdogEvent>, msg: impl Into<String>) {
    let _ = tx.send(WatchdogEvent::Log(msg.into()));
}

async fn sleep_or_shutdown(duration: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(duration) => false,
        res = shutdown_rx.changed() => res.is_err() || *shutdown_rx.borrow(),
    }
}

/// Initial session state when starting [`run_watchdog_with_initial`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InitialSession {
    /// Start disconnected and wait for connectivity probes to trigger login.
    #[default]
    Disconnected,
    /// Start from an already-authenticated session with an optional heartbeat interval.
    Connected {
        heartbeat_interval: Option<Duration>,
    },
}

/// Run the single-account watchdog loop until `shutdown_rx` becomes `true` or a fatal error occurs.
pub async fn run_watchdog<B: AuthBackend>(
    backend: &B,
    config: WatchdogConfig,
    events_tx: mpsc::UnboundedSender<WatchdogEvent>,
    shutdown_rx: watch::Receiver<bool>,
) {
    run_watchdog_with_initial(
        backend,
        config,
        InitialSession::Disconnected,
        events_tx,
        shutdown_rx,
    )
    .await;
}

/// Run the watchdog loop starting from an explicit [`InitialSession`] state.
pub async fn run_watchdog_with_initial<B: AuthBackend>(
    backend: &B,
    config: WatchdogConfig,
    initial: InitialSession,
    events_tx: mpsc::UnboundedSender<WatchdogEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut interval = tokio::time::interval(config.check_interval);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut needs_auth_hits: u8 = 0;
    let mut retry_attempt: usize = 0;
    let mut recent_logins: VecDeque<Instant> = VecDeque::new();
    let (mut is_connected, mut next_heartbeat) = match initial {
        InitialSession::Disconnected => {
            emit_state(&events_tx, SessionState::Disconnected);
            (false, None)
        }
        InitialSession::Connected { heartbeat_interval } => {
            let now = Instant::now();
            recent_logins.push_back(now);
            emit_state(&events_tx, SessionState::Connected);
            (true, heartbeat_interval.map(|d| now + d))
        }
    };

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        tokio::select! {
            _ = interval.tick() => {}
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }

        match backend.check_connectivity().await {
            ConnectivityStatus::Online => {
                needs_auth_hits = 0;
                retry_attempt = 0;
                if is_connected
                    && let Some(due) = next_heartbeat
                    && Instant::now() >= due
                {
                    match backend.heartbeat().await {
                        Ok(next_in) => {
                            next_heartbeat = Some(Instant::now() + next_in);
                            emit_log(
                                &events_tx,
                                format!("心跳保活成功，{} 秒后再次发送", next_in.as_secs()),
                            );
                        }
                        Err(err) if err.kind.stops_failover() => {
                            emit_log(
                                &events_tx,
                                format!("心跳被拒绝 ({}): 准备重新认证", err.message),
                            );
                            is_connected = false;
                            next_heartbeat = None;
                            emit_state(&events_tx, SessionState::Disconnected);
                        }
                        Err(err) => {
                            emit_log(
                                &events_tx,
                                format!("心跳暂未成功 ({}): 将继续重试", err.message),
                            );
                            next_heartbeat = Some(Instant::now() + config.check_interval);
                        }
                    }
                }
            }
            ConnectivityStatus::NeedsAuth => {
                needs_auth_hits = needs_auth_hits.saturating_add(1);
                if needs_auth_hits < config.double_302_threshold {
                    emit_log(
                        &events_tx,
                        format!(
                            "检测到认证重定向 ({}/{})",
                            needs_auth_hits, config.double_302_threshold
                        ),
                    );
                    continue;
                }
                needs_auth_hits = 0;

                // Prune old logins outside sliding window.
                let now = Instant::now();
                while let Some(&ts) = recent_logins.front() {
                    if now.duration_since(ts) >= config.rate_limit_window {
                        recent_logins.pop_front();
                    } else {
                        break;
                    }
                }

                if recent_logins.len() >= config.rate_limit_max_logins {
                    let secs = config.rate_limit_cooldown.as_secs();
                    emit_log(
                        &events_tx,
                        format!(
                            "触发登录频率保护（{} 秒内已登录 {} 次），冷却 {} 秒",
                            config.rate_limit_window.as_secs(),
                            recent_logins.len(),
                            secs
                        ),
                    );
                    emit_state(&events_tx, SessionState::Cooldown { seconds: secs });
                    recent_logins.clear();
                    if sleep_or_shutdown(config.rate_limit_cooldown, &mut shutdown_rx).await {
                        break;
                    }
                    continue;
                }

                if is_connected {
                    is_connected = false;
                    next_heartbeat = None;
                }
                emit_state(&events_tx, SessionState::Connecting);
                recent_logins.push_back(now);

                match backend.login().await {
                    Ok(hb_interval) => {
                        is_connected = true;
                        retry_attempt = 0;
                        next_heartbeat = hb_interval.map(|d| Instant::now() + d);
                        emit_state(&events_tx, SessionState::Connected);
                        emit_log(&events_tx, "看门狗重连成功");
                    }
                    Err(fail) if fail.kind == AuthErrorKind::Fatal => {
                        emit_log(
                            &events_tx,
                            format!("认证出现致命错误，已停止自动重试：{}", fail.message),
                        );
                        emit_state(&events_tx, SessionState::FatalError(fail.message));
                        return;
                    }
                    Err(fail) => {
                        let wait = if fail.kind == AuthErrorKind::Slow {
                            config
                                .backoff_schedule
                                .last()
                                .copied()
                                .unwrap_or(config.rate_limit_cooldown)
                        } else {
                            let idx =
                                retry_attempt.min(config.backoff_schedule.len().saturating_sub(1));
                            retry_attempt += 1;
                            config
                                .backoff_schedule
                                .get(idx)
                                .copied()
                                .unwrap_or(config.check_interval)
                        };
                        emit_log(
                            &events_tx,
                            format!("重连失败（{}），{} 秒后重试", fail.message, wait.as_secs()),
                        );
                        emit_state(
                            &events_tx,
                            SessionState::Cooldown {
                                seconds: wait.as_secs(),
                            },
                        );
                        if sleep_or_shutdown(wait, &mut shutdown_rx).await {
                            break;
                        }
                    }
                }
            }
            ConnectivityStatus::NetworkError => {
                needs_auth_hits = 0;
                emit_log(&events_tx, "当前网络检测点均不可达，等待网络恢复");
            }
        }
    }

    if is_connected {
        emit_log(&events_tx, "正在优雅下线...");
        backend.logout().await;
    }
    emit_state(&events_tx, SessionState::Disconnected);
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct MockBackend {
        probes: Mutex<VecDeque<ConnectivityStatus>>,
        login_results: Mutex<VecDeque<Result<Option<Duration>, LoginFailure>>>,
        login_calls: AtomicUsize,
        heartbeat_calls: AtomicUsize,
        logout_calls: AtomicUsize,
    }

    impl MockBackend {
        fn new(
            probes: Vec<ConnectivityStatus>,
            logins: Vec<Result<Option<Duration>, LoginFailure>>,
        ) -> Self {
            Self {
                probes: Mutex::new(probes.into()),
                login_results: Mutex::new(logins.into()),
                login_calls: AtomicUsize::new(0),
                heartbeat_calls: AtomicUsize::new(0),
                logout_calls: AtomicUsize::new(0),
            }
        }
    }

    impl AuthBackend for MockBackend {
        async fn check_connectivity(&self) -> ConnectivityStatus {
            self.probes
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(ConnectivityStatus::Online)
        }

        async fn login(&self) -> Result<Option<Duration>, LoginFailure> {
            self.login_calls.fetch_add(1, Ordering::SeqCst);
            self.login_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(None))
        }

        async fn heartbeat(&self) -> Result<Duration, LoginFailure> {
            self.heartbeat_calls.fetch_add(1, Ordering::SeqCst);
            Ok(Duration::from_secs(60))
        }

        async fn logout(&self) {
            self.logout_calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn fast_config() -> WatchdogConfig {
        WatchdogConfig {
            check_interval: Duration::from_millis(10),
            double_302_threshold: 2,
            rate_limit_window: Duration::from_secs(10),
            rate_limit_max_logins: 2,
            rate_limit_cooldown: Duration::from_secs(60),
            backoff_schedule: vec![Duration::from_millis(10)],
        }
    }

    #[tokio::test]
    async fn single_302_does_not_trigger_login_but_double_does_and_shutdown_logs_out() {
        let backend = std::sync::Arc::new(MockBackend::new(
            vec![
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::Online,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
            ],
            vec![Ok(Some(Duration::from_secs(60)))],
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let b = std::sync::Arc::clone(&backend);
        let task = tokio::spawn(async move {
            run_watchdog(&*b, fast_config(), tx, shutdown_rx).await;
        });

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(backend.login_calls.load(Ordering::SeqCst), 1);

        shutdown_tx.send(true).unwrap();
        task.await.unwrap();
        assert_eq!(backend.logout_calls.load(Ordering::SeqCst), 1);

        let mut saw_connected = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, WatchdogEvent::StateChanged(SessionState::Connected)) {
                saw_connected = true;
            }
        }
        assert!(saw_connected);
    }

    #[tokio::test]
    async fn rate_limit_triggers_cooldown_after_two_logins() {
        let backend = std::sync::Arc::new(MockBackend::new(
            vec![
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
            ],
            vec![Ok(None), Ok(None)],
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let b = std::sync::Arc::clone(&backend);
        let task = tokio::spawn(async move {
            run_watchdog(&*b, fast_config(), tx, shutdown_rx).await;
        });

        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(backend.login_calls.load(Ordering::SeqCst), 2);
        shutdown_tx.send(true).unwrap();
        task.await.unwrap();

        let mut saw_cooldown = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(
                ev,
                WatchdogEvent::StateChanged(SessionState::Cooldown { seconds: 60 })
            ) {
                saw_cooldown = true;
            }
        }
        assert!(saw_cooldown);
    }

    #[tokio::test]
    async fn fatal_error_stops_auto_retry_immediately() {
        let backend = std::sync::Arc::new(MockBackend::new(
            vec![
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
                ConnectivityStatus::NeedsAuth,
            ],
            vec![Err(LoginFailure {
                kind: AuthErrorKind::Fatal,
                message: "wrong password".into(),
            })],
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_shutdown_tx, shutdown_rx) = watch::channel(false);

        run_watchdog(&*backend, fast_config(), tx, shutdown_rx).await;
        assert_eq!(backend.login_calls.load(Ordering::SeqCst), 1);

        let mut saw_fatal = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, WatchdogEvent::StateChanged(SessionState::FatalError(_))) {
                saw_fatal = true;
            }
        }
        assert!(saw_fatal);
    }

    #[tokio::test]
    async fn already_connected_session_stays_connected_sends_heartbeat_and_logs_out_on_shutdown() {
        let backend = std::sync::Arc::new(MockBackend::new(
            vec![ConnectivityStatus::Online; 10],
            vec![],
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let b = std::sync::Arc::clone(&backend);
        let task = tokio::spawn(async move {
            run_watchdog_with_initial(
                &*b,
                fast_config(),
                InitialSession::Connected {
                    heartbeat_interval: Some(Duration::from_millis(25)),
                },
                tx,
                shutdown_rx,
            )
            .await;
        });

        tokio::time::sleep(Duration::from_millis(120)).await;
        let mut states_before_shutdown = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let WatchdogEvent::StateChanged(st) = ev {
                states_before_shutdown.push(st);
            }
        }
        assert_eq!(
            states_before_shutdown.first(),
            Some(&SessionState::Connected),
            "watchdog started from Connected must emit Connected first, got {states_before_shutdown:?}"
        );
        assert!(
            !states_before_shutdown.contains(&SessionState::Disconnected),
            "watchdog must not emit Disconnected while online, got {states_before_shutdown:?}"
        );
        assert_eq!(backend.login_calls.load(Ordering::SeqCst), 0);
        assert!(
            backend.heartbeat_calls.load(Ordering::SeqCst) >= 1,
            "watchdog must send heartbeat for initially connected session"
        );

        shutdown_tx.send(true).unwrap();
        task.await.unwrap();
        assert_eq!(backend.logout_calls.load(Ordering::SeqCst), 1);

        let mut last_state = None;
        while let Ok(ev) = rx.try_recv() {
            if let WatchdogEvent::StateChanged(st) = ev {
                last_state = Some(st);
            }
        }
        assert_eq!(last_state, Some(SessionState::Disconnected));
    }
}
