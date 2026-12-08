//! Fixture data kept for the prototype tests. The live window reads sessions from kithd.
//! Fields are sample content; the tests only check that each profile has some.
#![allow(dead_code)]

use kith_protocol::memory::MemoryScope;
use kith_protocol::permission::Risk;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProfileKind {
    Coding,
    Daily,
}

impl ProfileKind {
    pub const ALL: [ProfileKind; 2] = [ProfileKind::Coding, ProfileKind::Daily];

    pub fn index(self) -> usize {
        match self {
            ProfileKind::Coding => 0,
            ProfileKind::Daily => 1,
        }
    }

    #[cfg(test)]
    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(ProfileKind::Coding)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            ProfileKind::Coding => "profile-coding",
            ProfileKind::Daily => "profile-daily",
        }
    }

    /// Coding opens the activity drawer by default; the daily assistant keeps it out of the way.
    pub fn drawer_default_open(self) -> bool {
        matches!(self, ProfileKind::Coding)
    }
}

pub struct SessionItem {
    #[expect(dead_code, reason = "will become the kithd session id")]
    pub id: &'static str,
    pub title: &'static str,
    pub when: &'static str,
    pub group: SessionGroup,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionGroup {
    Today,
    Earlier,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Done,
    Error,
    Waiting,
}

pub struct ToolCall {
    pub id: &'static str,
    pub name: &'static str,
    pub target: &'static str,
    pub status: ToolStatus,
    pub duration: &'static str,
    pub output: &'static str,
}

pub struct Approval {
    #[expect(dead_code, reason = "will become the kithd approval request id")]
    pub id: &'static str,
    pub tool: &'static str,
    pub detail: &'static str,
    pub risk: Risk,
    /// Shown as a quoted preview (command line, message body…).
    pub preview: &'static str,
}

pub enum Block {
    Markdown(&'static str),
    Tool(ToolCall),
    Approval(Approval),
}

pub enum Turn {
    User(&'static str),
    Assistant(Vec<Block>),
}

pub struct Activity {
    pub name: &'static str,
    pub target: &'static str,
    pub status: ToolStatus,
    pub time: &'static str,
}

pub struct Decision {
    pub summary: &'static str,
    pub allowed: bool,
    /// i18n key of who decided (`approval.by.*`).
    pub by_key: &'static str,
    pub time: &'static str,
}

pub struct MemoryEntry {
    pub scope: MemoryScope,
    pub text: &'static str,
    pub pending: bool,
}

pub fn sessions(profile: ProfileKind) -> Vec<SessionItem> {
    use SessionGroup::*;
    let s = |id, title, when, group| SessionItem { id, title, when, group };
    match profile {
        ProfileKind::Coding => vec![
            s("c1", "给 SSE 事件加 seq 与断线续传", "刚刚", Today),
            s("c2", "重构权限引擎的规则分层", "42 分钟前", Today),
            s("c3", "修复 glob 工具忽略 .gitignore", "昨天", Earlier),
            s("c4", "调研上下文压缩策略", "周三", Earlier),
            s("c5", "M0 里程碑任务拆分", "周一", Earlier),
        ],
        ProfileKind::Daily => vec![
            s("d1", "妈妈生日与周末聚餐安排", "刚刚", Today),
            s("d2", "本周晚餐菜谱", "今天上午", Today),
            s("d3", "整理报税材料", "昨天", Earlier),
            s("d4", "孩子学校的家长会通知", "周二", Earlier),
        ],
    }
}

pub fn conversation(profile: ProfileKind) -> Vec<Turn> {
    match profile {
        ProfileKind::Coding => vec![
            Turn::User("给 kithd 的 SSE 事件加上 seq，并支持 Last-Event-ID 断线续传。先看看现在的实现。"),
            Turn::Assistant(vec![
                Block::Markdown("好的，我先读一下路由和事件类型，再决定怎么改。"),
                Block::Tool(ToolCall {
                    id: "t-read",
                    name: "read",
                    target: "crates/kithd/src/routes.rs",
                    status: ToolStatus::Done,
                    duration: "0.1s",
                    output: "     1\tuse axum::{Json, Router, routing::get};\n     2\tuse serde_json::{Value, json};\n     3\t\n     4\tpub fn router() -> Router {\n     5\t    Router::new()\n     6\t        .route(\"/healthz\", get(|| async { \"ok\" }))\n     7\t        .route(\"/v1/version\", get(version))\n     8\t}",
                }),
                Block::Tool(ToolCall {
                    id: "t-grep",
                    name: "grep",
                    target: "EventEnvelope",
                    status: ToolStatus::Done,
                    duration: "0.3s",
                    output: "crates/kith-protocol/src/event.rs:12:pub struct EventEnvelope {\ncrates/kith-protocol/src/command.rs:38:    use crate::event::{AgentEvent, EventEnvelope};\n(共 6 处匹配)",
                }),
                Block::Markdown(
                    "`EventEnvelope` 已经带了 `seq`，但 kithd 还没有按 session 分配。我的计划：\n\n1. 在 `SessionHub` 里为每个 session 维护单调递增的 `next_seq`\n2. SSE 的 `id:` 直接使用 `seq`\n3. 重连时按 `Last-Event-ID` 从 `entries` 表补发\n\n核心改动大致是这样：\n\n```rust\nlet seq = hub.next_seq(&session_id);\nSse::event()\n    .id(seq.to_string())\n    .json_data(&envelope)\n```\n\n先跑一遍现有测试确认基线是绿的。",
                ),
                Block::Approval(Approval {
                    id: "a-bash",
                    tool: "bash",
                    detail: "在 kith 工作目录执行",
                    risk: Risk::Exec,
                    preview: "cargo test -p kith-core",
                }),
            ]),
        ],
        ProfileKind::Daily => vec![
            Turn::User("下周三是妈妈生日，帮我看看家里那几天的安排，再提醒大家周六一起吃个饭。"),
            Turn::Assistant(vec![
                Block::Markdown("我先看一下家庭日历，再想想怎么安排比较轻松。"),
                Block::Tool(ToolCall {
                    id: "t-cal",
                    name: "calendar.list_events",
                    target: "下周三 – 下周六",
                    status: ToolStatus::Done,
                    duration: "0.4s",
                    output: "周三 19:00  （空闲）\n周四 08:30  爸爸：牙科复诊\n周六 10:00  孩子：游泳课",
                }),
                Block::Markdown(
                    "周三晚上没有安排，可以这样：\n\n- **周三 19:00**　在家给妈妈庆祝，蛋糕提前一天订好\n- **周六 18:30**　家庭聚餐，游泳课结束后正好赶得上\n\n> 妈妈对芒果过敏，订蛋糕时记得避开。我已经记在家庭备忘里了。\n\n要不要我给家人群发一条提醒？",
                ),
                Block::Approval(Approval {
                    id: "a-msg",
                    tool: "messages.send",
                    detail: "发送给「家人群」，所有人都会看到",
                    risk: Risk::Critical,
                    preview: "周六 18:30 家庭聚餐，大家记得空出时间～ 周三是妈妈生日，晚上 19:00 回家吃蛋糕 🎂",
                }),
            ]),
        ],
    }
}

pub fn activities(profile: ProfileKind) -> Vec<Activity> {
    use ToolStatus::*;
    let a = |name, target, status, time| Activity { name, target, status, time };
    match profile {
        ProfileKind::Coding => vec![
            a("task · explore", "梳理 kithd 的会话与事件分发", Running, "12 秒"),
            a("bash", "cargo test -p kith-core", Waiting, "等待中"),
            a("edit", "crates/kithd/src/routes.rs", Done, "刚刚"),
            a("grep", "EventEnvelope", Done, "1 分钟前"),
            a("read", "crates/kithd/src/routes.rs", Done, "1 分钟前"),
            a("bash", "cargo check --workspace", Error, "8 分钟前"),
        ],
        ProfileKind::Daily => vec![
            a("messages.send", "家人群", Waiting, "等待中"),
            a("calendar.list_events", "下周三 – 下周六", Done, "刚刚"),
            a("memory.recall", "妈妈 过敏", Done, "刚刚"),
        ],
    }
}

pub fn decisions(profile: ProfileKind) -> Vec<Decision> {
    let d = |summary, allowed, by_key, time| Decision { summary, allowed, by_key, time };
    match profile {
        ProfileKind::Coding => vec![
            d("cargo check --workspace", true, "approval-by-classifier", "8 分钟前"),
            d("写入 crates/kithd/src/routes.rs", true, "approval-by-mode", "刚刚"),
            d("git push origin main", false, "approval-by-rule", "昨天"),
        ],
        ProfileKind::Daily => {
            vec![
                d("读取家庭日历", true, "approval-by-rule", "刚刚"),
                d("订购蛋糕（外部网站）", false, "approval-by-human", "昨天"),
            ]
        }
    }
}

pub fn memories(profile: ProfileKind) -> Vec<MemoryEntry> {
    let m = |scope, text, pending| MemoryEntry { scope, text, pending };
    match profile {
        ProfileKind::Coding => vec![
            m(MemoryScope::Profile, "项目使用 Rust 2024，提交信息用英文", false),
            m(MemoryScope::Profile, "不要运行 git push，除非我明确说了", false),
            m(MemoryScope::Profile, "测试命令是 cargo test --workspace", true),
            m(MemoryScope::User, "Johnny，喜欢简洁直接的中文回答", false),
            m(MemoryScope::Workspace, "所有改动合并前必须通过 clippy 与 fmt", false),
        ],
        ProfileKind::Daily => vec![
            m(MemoryScope::Profile, "晚餐偏清淡，少油少盐", false),
            m(MemoryScope::Profile, "周六家庭聚餐固定在 18:30", true),
            m(MemoryScope::User, "时区 Asia/Singapore，早上 8 点前不要提醒我", false),
            m(MemoryScope::Workspace, "妈妈对芒果过敏", false),
            m(MemoryScope::Workspace, "家里 Wi-Fi 密码贴在路由器背面", false),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_has_content() {
        for p in ProfileKind::ALL {
            assert!(!sessions(p).is_empty());
            assert!(!conversation(p).is_empty());
            assert!(!memories(p).is_empty());
            assert_eq!(ProfileKind::from_index(p.index()), p);
        }
    }

    #[test]
    fn drawer_defaults_follow_the_brief() {
        assert!(ProfileKind::Coding.drawer_default_open());
        assert!(!ProfileKind::Daily.drawer_default_open());
    }
}
