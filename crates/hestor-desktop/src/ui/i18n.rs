//! Placeholder i18n: a local `key -> text` function.
//!
//! REPLACEMENT POINT: `feat/deepseek-datamodel` is building the `hestor-i18n` crate. When it lands,
//! delete the table below and re-export its lookup here (`pub use hestor_i18n::t;`) — every call
//! site goes through [`t`], so nothing else in the UI has to change. Default locale: zh-CN.

use gpui_kit::SharedString;

/// Looks up UI copy by stable key. Unknown keys render as the key itself so gaps are visible.
pub fn t(key: &'static str) -> SharedString {
    zh_cn(key).unwrap_or(key).into()
}

fn zh_cn(key: &str) -> Option<&'static str> {
    Some(match key {
        // app / chrome
        "app.name" => "Hestor",
        "app.connected" => "hestd 已连接",
        "toolbar.search" => "搜索与命令",
        "toolbar.theme.light" => "切换到亮色",
        "toolbar.theme.dark" => "切换到暗色",
        "toolbar.drawer.show" => "显示右侧面板",
        "toolbar.drawer.hide" => "收起右侧面板",
        // sidebar
        "profile.coding" => "编码",
        "profile.daily" => "日常助手",
        "sidebar.sessions" => "会话",
        "sidebar.new_session" => "新会话",
        "sidebar.today" => "今天",
        "sidebar.earlier" => "更早",
        "sidebar.workspace.household" => "家庭",
        "sidebar.workspace.team" => "团队",
        "sidebar.settings" => "设置",
        // chat
        "chat.composer.placeholder" => "给 Hestor 发消息…",
        "chat.composer.send" => "发送",
        "chat.composer.attach" => "添加附件",
        "chat.mock_reply" => "这是原型界面，尚未连接 hestd，所以暂时无法回复。",
        // tool card
        "tool.status.running" => "运行中",
        "tool.status.done" => "已完成",
        "tool.status.error" => "失败",
        "tool.status.waiting" => "等待审批",
        "tool.status.denied" => "已拒绝",
        // approval
        "approval.title" => "需要你的确认",
        "approval.allow" => "允许",
        "approval.deny" => "拒绝",
        "approval.always" => "总是允许",
        "approval.always.session" => "仅本会话",
        "approval.always.profile" => "此 Profile",
        "approval.always.user" => "我的所有 Profile",
        "approval.always.workspace" => "整个工作区（需管理员）",
        "approval.allowed" => "已允许",
        "approval.denied" => "已拒绝",
        "approval.risk.r0" => "只读",
        "approval.risk.r1" => "本地修改",
        "approval.risk.r2" => "执行命令",
        "approval.risk.r3" => "对外可见",
        "approval.by.human" => "手动",
        "approval.by.rule" => "规则",
        "approval.by.mode" => "模式",
        "approval.by.classifier" => "自动审核",
        // permission modes
        "mode.manual" => "手动审批",
        "mode.accept_edits" => "自动接受编辑",
        "mode.auto" => "自动",
        "mode.plan" => "仅规划",
        // drawer
        "drawer.title" => "活动",
        "drawer.tab.tools" => "工具活动",
        "drawer.tab.approvals" => "审批",
        "drawer.tab.memory" => "记忆",
        "drawer.tools.running" => "进行中",
        "drawer.tools.finished" => "已完成",
        "drawer.approvals.pending" => "待处理",
        "drawer.approvals.history" => "最近决定",
        "drawer.approvals.empty" => "没有待处理的审批",
        "drawer.memory.hint" => "冲突时按 Profile > 用户 > 工作区 取值",
        "memory.scope.profile" => "Profile",
        "memory.scope.user" => "用户",
        "memory.scope.workspace" => "工作区",
        "memory.pending" => "待确认",
        "memory.profile.desc" => "仅当前 Profile 可见",
        "memory.user.desc" => "仅你本人，跨 Profile",
        "memory.workspace.desc" => "工作区成员共享",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_key_is_chinese_and_unknown_falls_back_to_key() {
        assert_eq!(t("approval.allow").as_ref(), "允许");
        assert_eq!(t("no.such.key").as_ref(), "no.such.key");
    }
}
