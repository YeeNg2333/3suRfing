//! Server error-code lookup table ported from ESurfingClient-CVersion `ErrorCode.c`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthErrorKind {
    None,
    Transient,
    Slow,
    Fatal,
}

impl AuthErrorKind {
    pub fn stops_failover(self) -> bool {
        matches!(self, Self::Fatal | Self::Slow)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Transient => "临时错误",
            Self::Slow => "可自愈错误",
            Self::Fatal => "需人工处理",
            Self::None => "未知",
        }
    }
}

const ERROR_TABLE: &[(&str, AuthErrorKind, &str)] = &[
    // Sub-Error: RADIUS / ACS
    (
        "11010000",
        AuthErrorKind::Transient,
        "找不到 SDX 信息，请确认校园网端口是否已开通",
    ),
    (
        "11064000",
        AuthErrorKind::Slow,
        "登录过于频繁，请过一段时间再试",
    ),
    (
        "13001000",
        AuthErrorKind::Fatal,
        "认证请求被拒绝，请确认账号密码是否正确、账号是否欠费",
    ),
    (
        "13003000",
        AuthErrorKind::Transient,
        "认证服务器忙，请稍后再试",
    ),
    (
        "13004000",
        AuthErrorKind::Transient,
        "登录失败，可能是账号密码错误、欠费或账号状态异常",
    ),
    (
        "13005000",
        AuthErrorKind::Transient,
        "请求认证超时，请检查网络后重试",
    ),
    ("13012000", AuthErrorKind::Fatal, "账号或密码错误"),
    (
        "13014000",
        AuthErrorKind::Slow,
        "终端数超出限制，请先退出其他已登录终端",
    ),
    (
        "13015000",
        AuthErrorKind::Slow,
        "账户余额不足，请充值后重试",
    ),
    (
        "13016000",
        AuthErrorKind::Fatal,
        "输入的账号不存在，账号无需加 @ 后缀",
    ),
    ("13017000", AuthErrorKind::Slow, "账号欠费，请充值后重试"),
    (
        "13018000",
        AuthErrorKind::Fatal,
        "拨号类型错误，该账号不支持 portal 认证",
    ),
    (
        "13019000",
        AuthErrorKind::Fatal,
        "终端类型错误，该账号不支持当前终端类型拨号",
    ),
    ("13020000", AuthErrorKind::Slow, "体验活动已结束"),
    ("13021000", AuthErrorKind::Slow, "体验账号已过期"),
    (
        "13022000",
        AuthErrorKind::Slow,
        "今日体验时长已用完，请明天再试",
    ),
    // Error-Code: portal auth service
    (
        "140001",
        AuthErrorKind::Transient,
        "服务端认为这是无效的请求",
    ),
    (
        "140002",
        AuthErrorKind::Fatal,
        "客户端版本不正确，请更新客户端",
    ),
    (
        "140011",
        AuthErrorKind::Fatal,
        "服务端拿到的客户端 MAC 地址无效",
    ),
    (
        "140013",
        AuthErrorKind::Fatal,
        "算法 ID 已失效，请更新客户端",
    ),
    (
        "140014",
        AuthErrorKind::Transient,
        "登录校验失败，请稍后重试",
    ),
    ("140015", AuthErrorKind::Fatal, "校验值错误，请检查账号配置"),
    ("140100", AuthErrorKind::Fatal, "账号或密码错误，请重新输入"),
    (
        "140103",
        AuthErrorKind::Transient,
        "网关可容纳的接入数已满，请稍后重试",
    ),
    ("140104", AuthErrorKind::Fatal, "对应的用户不存在"),
    (
        "140105",
        AuthErrorKind::Fatal,
        "用户账号受限，请联系校园网络维护人员",
    ),
    ("140200", AuthErrorKind::Transient, "密钥过期，请重新认证"),
    ("140300", AuthErrorKind::Transient, "正在等待终端发起认证"),
    ("140301", AuthErrorKind::Transient, "正在等待服务端进行验证"),
    // Error-Code: network & connection
    (
        "101",
        AuthErrorKind::Transient,
        "网络不通，请检查本机 IP、网关与 DNS",
    ),
    (
        "102",
        AuthErrorKind::Transient,
        "网络异常，登录信息获取失败",
    ),
    (
        "103",
        AuthErrorKind::Transient,
        "网络异常，拨号请求发送失败",
    ),
    (
        "104",
        AuthErrorKind::Transient,
        "网络异常，获取 ticket 失败",
    ),
    (
        "105",
        AuthErrorKind::Transient,
        "网络异常，网络状态检查失败",
    ),
    (
        "106",
        AuthErrorKind::Transient,
        "网络异常，下线请求发送失败",
    ),
    (
        "107",
        AuthErrorKind::Transient,
        "网络异常，请检查网线或 Wi-Fi 是否已断开",
    ),
    (
        "108",
        AuthErrorKind::Transient,
        "网络异常，请检查是否已接入校园网",
    ),
    ("109", AuthErrorKind::Transient, "连接客户端服务器失败"),
    ("140000", AuthErrorKind::None, "服务端没有记录错误"),
    ("301", AuthErrorKind::Transient, "连接数据库服务器失败"),
    ("302", AuthErrorKind::Transient, "连接前置服务器失败"),
    ("303", AuthErrorKind::Transient, "连接客户端服务器失败"),
    // Error-Code: account status
    (
        "401",
        AuthErrorKind::Slow,
        "该账号已在别处登录，若不是本人操作请及时改密码",
    ),
    (
        "403",
        AuthErrorKind::Fatal,
        "客户端版本已被停用，请更新客户端",
    ),
    ("315", AuthErrorKind::Slow, "已被其他终端踢下线"),
    (
        "20010005",
        AuthErrorKind::Fatal,
        "配置文件被破坏，请重新填写账号信息",
    ),
    (
        "20010009",
        AuthErrorKind::Slow,
        "网络已断开，或账号已在别处登录",
    ),
    (
        "-600",
        AuthErrorKind::Fatal,
        "检测到网络共享行为，账号被限制登录，请关闭共享",
    ),
];

fn find_code(code: &str) -> Option<(AuthErrorKind, &'static str)> {
    ERROR_TABLE
        .iter()
        .find(|&&(c, _, _)| c == code)
        .map(|&(_, kind, msg)| (kind, msg))
}

/// Look up server error classification; `sub_error` takes priority over `error_code`.
pub fn lookup_error_code(
    error_code: Option<&str>,
    sub_error: Option<&str>,
) -> (AuthErrorKind, Option<&'static str>) {
    if let Some(sub) = sub_error.filter(|s| !s.is_empty())
        && let Some((kind, msg)) = find_code(sub)
    {
        return (kind, Some(msg));
    }
    if let Some(err) = error_code.filter(|s| !s.is_empty())
        && let Some((kind, msg)) = find_code(err)
    {
        return (kind, Some(msg));
    }
    (AuthErrorKind::None, None)
}
