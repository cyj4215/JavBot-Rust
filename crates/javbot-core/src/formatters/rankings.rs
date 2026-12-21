use crate::formatters::ui::{TranslateFn, page_header};
use crate::models::ActorSearchResult;
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use crate::util::nav;

pub const RANK_PAGE_SIZE: usize = 10;
pub const RANK_SOURCE_PAGE_SIZE: usize = 20;
pub const RANK_MAX_ENTRIES: usize = RANK_SOURCE_PAGE_SIZE * 5;

pub fn rank_last_page(limit: usize) -> usize {
    if limit == 0 {
        return 1;
    }
    (RANK_MAX_ENTRIES - 1) / limit + 1
}

pub fn format_rankings(
    stars: &[ActorSearchResult],
    page: usize,
    limit: usize,
    t: TranslateFn<'_>,
    destination: &str,
) -> String {
    if stars.is_empty() {
        return t("rank_empty", &[]);
    }
    let icon = if destination == "rank" {
        "🏆"
    } else {
        "🌱"
    };
    let title = format!("{} {}", icon, t(&format!("{destination}_title"), &[]));
    let subtitle = t(&format!("{destination}_source"), &[&page.to_string()]);
    let mut lines = vec![page_header(&title, Some(&subtitle)), String::new()];
    let start = page.saturating_sub(1) * limit + 1;
    for (offset, star) in stars.iter().enumerate() {
        let idx = start + offset;
        let name = escape_html(&star.name);
        lines.push(format!("{idx}. <code>{name}</code>"));
    }
    if destination == "rank" {
        lines.push(String::new());
        lines.push(t("rank_number_hint", &[]));
    }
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
    rows.push(vec![InlineKeyboardButton::callback(
        t("nav_menu", &[]),
        nav::encode_nav("menu", &[]),
    )]);
    InlineKeyboardMarkup::new(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(key: &str, args: &[&str]) -> String {
        let template = match key {
            "rank_empty" => "暂无排行",
            "rank_title" => "热门排行",
            "rank_source" => "来源第 {} 页",
            "rookie_title" => "新人",
            "rookie_source" => "新人第 {} 页",
            "rank_number_hint" => "发送序号查看",
            "rank_prev" => "上一页",
            "rank_next" => "下一页",
            "nav_menu" => "主菜单",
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

    #[test]
    fn empty_and_rank_text() {
        assert_eq!(format_rankings(&[], 1, 20, &tf, "rank"), "暂无排行");
        let stars = vec![
            ActorSearchResult {
                name: "Actress <A>".to_string(),
                ..Default::default()
            },
            ActorSearchResult {
                name: "Actress B".to_string(),
                ..Default::default()
            },
        ];
        let text = format_rankings(&stars, 2, 20, &tf, "rank");
        assert_eq!(
            text,
            "<b>🏆 热门排行</b>\n<i>来源第 2 页</i>\n━━━━━━━━━━━━━━━━\n\n21. <code>Actress &lt;A&gt;</code>\n22. <code>Actress B</code>\n\n发送序号查看"
        );
        let rookie = format_rankings(&stars, 1, 20, &tf, "rookie");
        assert!(rookie.starts_with("<b>🌱 新人</b>\n<i>新人第 1 页</i>"));
        assert!(!rookie.contains("发送序号查看"));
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
        assert_eq!(kb.inline_keyboard[0][0].text, "下一页");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:2:limit:20")
        );
        assert_eq!(
            kb.inline_keyboard[1][0].callback_data.as_deref(),
            Some("nav:page:menu")
        );

        let kb = build_rank_keyboard(20, 5, false, &tf, "rank", true);
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "上一页");
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rank:page:4:limit:20")
        );

        let kb = build_rank_keyboard(0, 100, false, &tf, "rank", true);
        assert!(!kb.inline_keyboard.is_empty());
        let kb = build_rank_keyboard(20, 1, false, &tf, "rookie", true);
        assert_eq!(
            kb.inline_keyboard[0][0].callback_data.as_deref(),
            Some("nav:page:rookie:page:2:limit:20")
        );
        let kb = build_rank_keyboard(20, 1, false, &tf, "rookie", false);
        assert_eq!(kb.inline_keyboard.len(), 1);
    }
}
