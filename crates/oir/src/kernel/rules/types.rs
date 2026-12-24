/// 规则效果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Allow,
    Ask,
    Deny,
}

/// 一条解析后的权限规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub effect: Effect,
    /// 规则原文（去除首尾空白，用于消息与持久化）。
    pub text: String,
    pub tool: String,
    /// `None` 表示规则只写了工具名。
    pub spec: Option<String>,
    /// 来自用户自己的配置，而不是仓库共享的 `.oi/config.json`。
    pub trusted: bool,
}

/// 解析规则时可能出现的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    Unterminated,
    InvalidTool,
}
/// 规则匹配的调用形状。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Shell,
    Path,
    Url,
    Other,
}

/// 规则实际匹配的对象。
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub tool: &'a str,
    pub kind: Kind,
    /// bash 为命令；路径工具为规范绝对路径；web_fetch 为 URL。
    pub subject: &'a str,
    /// 相对路径规则的展开基准。
    pub cwd: &'a str,
    pub home: &'a str,
}

/// 规则集合（配置规则在前，会话规则在后）。
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub rules: Vec<Rule>,
}
