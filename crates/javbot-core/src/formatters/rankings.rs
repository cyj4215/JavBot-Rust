use crate::formatters::ui::TranslateFn;
use crate::models::ActorSearchResult;
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use crate::util::nav;

pub const RANK_PAGE_SIZE: usize = 10;
pub const RANK_SOURCE_PAGE_SIZE: usize = 20;
pub const RANK_MAX_ENTRIES: usize = RANK_SOURCE_PAGE_SIZE * 5;

/// A ranking row ready for rendering: the underlying star plus an optional
/// secondary metadata line (for example a rookie's debut date and works count).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RankDisplayEntry {
    pub star: ActorSearchResult,
    pub meta: Option<String>,
}

impl RankDisplayEntry {
    pub fn from_star(star: ActorSearchResult) -> Self {
        Self { star, meta: None }
    }
}

/// Read-only view over a ranking row so `format_rankings` accepts both plain
/// `ActorSearchResult` lists and richer `RankDisplayEntry` lists.
pub trait RankEntryView {
    fn star(&self) -> &ActorSearchResult;
    fn meta(&self) -> Option<&str> {
        None
    }
}

impl RankEntryView for ActorSearchResult {
    fn star(&self) -> &ActorSearchResult {
        self
    }
}

impl RankEntryView for RankDisplayEntry {
    fn star(&self) -> &ActorSearchResult {
        &self.star
    }

    fn meta(&self) -> Option<&str> {
        self.meta.as_deref()
    }
}

pub fn rank_last_page(limit: usize) -> usize {
    if limit == 0 {
        return 1;
    }
    (RANK_MAX_ENTRIES - 1) / limit + 1
}

pub fn format_rankings<T: RankEntryView>(
    entries: &[T],
    page: usize,
    limit: usize,
    t: TranslateFn<'_>,
    destination: &str,
) -> String {
    if entries.is_empty() {
        return t("rank_empty", &[]);
    }
    let title_key = if destination == "rank" {
        "rank_title"
    } else {
        "rookie_title"
    };
    let subtitle = t(&format!("{destination}_source"), &[&page.to_string()]);
    // Plain HTML card (copyable `<code>` names): title, subtitle, numbered
    // entries, then the number hint and source separated by blank lines.
    let mut lines = vec![
        format!("<b>{}</b>", t(title_key, &[])),
        format!("<i>{subtitle}</i>"),
    ];
    let start = page.saturating_sub(1) * limit + 1;
    for (offset, entry) in entries.iter().enumerate() {
        let idx = start + offset;
        let star = entry.star();
        let name = escape_html(&star.name);
        let mut item = format!("\n<b>{idx:02}</b>  <code>{name}</code>");
        if let Some(meta) = entry.meta().map(str::trim).filter(|meta| !meta.is_empty()) {
            item.push_str(&format!("\n<i>{}</i>", escape_html(meta)));
        }
        lines.push(item);
    }
    if destination == "rank" {
        lines.push(format!("\n<i>{}</i>", t("rank_number_hint", &[])));
    }
    lines.push(format!("\n<i>{subtitle}</i>"));
    lines.join("\n")
}

pub fn build_rank_keyboard(
    limit: usize,
    page: usize,
    _with_avatars: bool,
    t: TranslateFn<'_>,
    destination: &str,
    has_next: bool,
) -> InlineKeyboardMarkup {
    let limit = limit.clamp(1, 50);
    let page = if destination == "rank" {
        page.min(rank_last_page(limit)).max(1)
    } else {
        page.max(1)
    };
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
    if page > 1 {
        let callback = nav::encode_nav(
            destination,
            &[
                ("page", &(page - 1).to_string()),
                ("limit", &limit.to_string()),
            ],
        );
        nav_row.push(InlineKeyboardButton::callback(
            t("rank_prev", &[]),
            callback,
        ));
    }
    if has_next && (destination != "rank" || page < rank_last_page(limit)) {
        let callback = nav::encode_nav(
            destination,
            &[
                ("page", &(page + 1).to_string()),
                ("limit", &limit.to_string()),
            ],
        );
        nav_row.push(InlineKeyboardButton::callback(
            t("rank_next", &[]),
            callback,
        ));
    }
    if !nav_row.is_empty() {
        rows.push(nav_row);
    }
    let (other_destination, other_key) = if destination == "rank" {
        ("rookie", "menu_rookie")
    } else {
        ("rank", "menu_rank")
    };
    rows.push(vec![
        InlineKeyboardButton::callback(
            t(other_key, &[]),
            nav::encode_nav(other_destination, &[("page", "1")]),
        ),
        InlineKeyboardButton::callback(t("nav_menu", &[]), nav::encode_nav("menu", &[])),
    ]);
    InlineKeyboardMarkup::new(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "rank_empty" => "暂无排行",
            "rank_title" => "🏆 热门女优排行榜",
            "rookie_title" => "🌱 近期出道女优",
            "rank_source" => "📄 来源第 {} 页",
            "rookie_source" => "📄 新人第 {} 页",
            "rank_number_hint" => "💡 发送序号查看",
            "rank_prev" => "⬅️ 上一页",
            "rank_next" => "下一页 ➡️",
            "nav_menu" => "主菜单",
            "menu_rank" => "热门榜",
            "menu_rookie" => "新人榜",
            other => other,
        };
        let mut out = template.to_string();
        for arg in args {
            if let Some(pos) = out.find("{}") {
                out.replace_range(pos..pos + 2, arg);
            }
        }
        out
    }

    fn star(name: &str) -> ActorSearchResult {
        ActorSearchResult {
            name: name.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn empty_and_rank_text() {
        assert_eq!(
            format_rankings(&[] as &[ActorSearchResult], 1, 20, &tf, "rank"),
            "暂无排行"
        );
        let stars = vec![star("Actress <A>"), star("Actress B")];
        let text = format_rankings(&stars, 2, 20, &tf, "rank");
        assert_eq!(
            text,
            "<b>🏆 热门女优排行榜</b>\n<i>📄 来源第 2 页</i>\n\n<b>21</b>  <code>Actress &lt;A&gt;</code>\n\n<b>22</b>  <code>Actress B</code>\n\n<i>💡 发送序号查看</i>\n\n<i>📄 来源第 2 页</i>"
        );
        assert!(!text.contains("<h3>") && !text.contains("<footer>") && !text.contains("<p>"));
        let rookie = format_rankings(&stars, 1, 20, &tf, "rookie");
        assert!(rookie.starts_with("<b>🌱 近期出道女优</b>\n<i>📄 新人第 1 页</i>\n\n<b>01</b>  <code>Actress &lt;A&gt;</code>"));
        assert!(rookie.ends_with("<i>📄 新人第 1 页</i>"));
        assert!(!rookie.contains("发送序号查看"));
    }

    #[test]
    fn rich_entries_render_rookie_meta_lines() {
        let entries = vec![
            RankDisplayEntry {
                star: star("Actress <A>"),
                meta: Some("📅 12-30 出道 · 🎬 0 部作品".to_string()),
            },
            RankDisplayEntry {
                star: star("Actress B"),
                meta: None,
            },
            RankDisplayEntry {
                star: star("Actress C"),
                meta: Some("<b>not markup</b>".to_string()),
            },
            RankDisplayEntry {
                star: star("Actress D"),
                meta: Some("   ".to_string()),
            },
        ];
        let rookie = format_rankings(&entries, 1, 20, &tf, "rookie");
        assert_eq!(
            rookie,
            "<b>🌱 近期出道女优</b>\n<i>📄 新人第 1 页</i>\n\n<b>01</b>  <code>Actress &lt;A&gt;</code>\n<i>📅 12-30 出道 · 🎬 0 部作品</i>\n\n<b>02</b>  <code>Actress B</code>\n\n<b>03</b>  <code>Actress C</code>\n<i>&lt;b&gt;not markup&lt;/b&gt;</i>\n\n<b>04</b>  <code>Actress D</code>\n\n<i>📄 新人第 1 页</i>"
        );
        let hot = format_rankings(&entries, 1, 20, &tf, "rank");
        assert!(hot.contains(
            "<b>01</b>  <code>Actress &lt;A&gt;</code>\n<i>📅 12-30 出道 · 🎬 0 部作品</i>"
        ));
        assert!(hot.ends_with("<i>💡 发送序号查看</i>\n\n<i>📄 来源第 1 页</i>"));
        // A page-2 slice keeps global numbering for rich rows too.
        let page2 = format_rankings(&entries[..1], 2, 10, &tf, "rookie");
        assert!(page2.contains("<b>11</b>  <code>Actress &lt;A&gt;</code>"));
    }

    #[test]
    fn rank_last_page_and_keyboard() {
        assert_eq!(RANK_PAGE_SIZE, 10);
        assert_eq!(RANK_SOURCE_PAGE_SIZE, 20);
        assert_eq!(RANK_MAX_ENTRIES, 100);
        assert_eq!(rank_last_page(20), 5);
        assert_eq!(rank_last_page(10), 10);

        let kb = build_rank_keyboard(20, 1, false, &tf, "rank", true);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "下一页 ➡️");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:2:limit:20")
        );
        assert_eq!(kb.inline_keyboard[1].len(), 2);
        assert_eq!(kb.inline_keyboard[1][0].text, "新人榜");
        assert_eq!(
            kb.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:rookie:page:1")
        );
        assert_eq!(kb.inline_keyboard[1][1].text, "主菜单");
        assert_eq!(
            kb.inline_keyboard[1][1].callback_data.as_deref(),
            Some("nav:page:menu")
        );

        let kb = build_rank_keyboard(20, 5, false, &tf, "rank", true);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "⬅️ 上一页");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:4:limit:20")
        );

        // Rank pages are clamped to the source-backed last page; no next button there.
        let kb = build_rank_keyboard(20, 99, false, &tf, "rank", true);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0].len(), 1);
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:4:limit:20")
        );

        let kb = build_rank_keyboard(0, 100, false, &tf, "rank", true);
        assert!(!kb.inline_keyboard.is_empty());
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:99:limit:1")
        );

        let kb = build_rank_keyboard(20, 1, false, &tf, "rookie", true);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rookie:page:2:limit:20")
        );
        assert_eq!(kb.inline_keyboard[1][0].text, "热门榜");
        assert_eq!(
            kb.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:rank:page:1")
        );
        assert_eq!(
            kb.inline_keyboard[1][1].callback_data.as_deref(),
            Some("nav:page:menu")
        );

        // Without a next page only the cross-link row remains (two buttons, one row).
        let kb = build_rank_keyboard(20, 1, false, &tf, "rookie", false);
        assert_eq!(kb.inline_keyboard.len(), 1);
        assert_eq!(kb.inline_keyboard[0].len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "热门榜");
        assert_eq!(
            kb.inline_keyboard[0][1].callback_data.as_deref(),
            Some("nav:page:menu")
        );

        let kb = build_rank_keyboard(20, 2, false, &tf, "rookie", false);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "⬅️ 上一页");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rookie:page:1:limit:20")
        );

        // Rookie page 0 is guarded to page 1 so prev is never emitted.
        let kb = build_rank_keyboard(20, 0, false, &tf, "rookie", true);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "下一页 ➡️");
    }
}
