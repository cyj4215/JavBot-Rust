use crate::callback::CallbackStore;
use crate::formatters::ui::{
    TranslateFn, join_blocks, rich_footer, rich_heading, rich_para, rich_title, truncate_chars,
};
use crate::telegram::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use crate::util::html::escape_html;
use crate::util::nav;
use crate::util::timefmt;

/// Maximum number of highlighted new works in one report.
pub const REPORT_MAX_HIGHLIGHT_WORKS: usize = 8;
/// Maximum number of highlighted works shown for a single actress.
pub const REPORT_MAX_WORKS_PER_GROUP: usize = 2;

const QUIET_NAMES_MAX: usize = 12;
const ACTRESS_NAME_MAX_CHARS: usize = 24;
const QUIET_NAME_MAX_CHARS: usize = 16;
const ID_MAX_CHARS: usize = 24;
const DATE_MAX_CHARS: usize = 16;
const TITLE_MAX_CHARS: usize = 48;
const RANGE_MAX_CHARS: usize = 16;
const UNKNOWN_DATE: &str = "未知";

/// One work line in the report. Text fields hold raw values; they are
/// trimmed, truncated and escaped only when rendered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReportWork {
    pub av_id: String,
    pub title: String,
    pub date: String,
    pub magnet_count: i64,
}

/// A highlighted actress group (new works first, at most two per group).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReportGroup {
    pub actress_name: String,
    pub works: Vec<ReportWork>,
}

/// Fallback shown when no favorite has a new work in the window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReportLatest {
    pub actress_name: String,
    pub work: ReportWork,
}

/// Everything the 3-day favorites report needs to render.
///
/// `range_start` and `range_end` are display labels in `MM-DD` form. All
/// limits (highlighted works, quiet names, field lengths) are enforced here
/// as well as in the collector, so the visible message always stays well
/// below Telegram's 4096-character limit (counted after entities parsing).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReportData {
    pub total_favorites: usize,
    pub checked_favorites: usize,
    pub range_start: String,
    pub range_end: String,
    pub recent_total: usize,
    pub recent_actresses: usize,
    pub groups: Vec<ReportGroup>,
    pub omitted_recent: usize,
    pub quiet_names: Vec<String>,
    pub unavailable: usize,
    pub latest_release: Option<ReportLatest>,
}

struct DisplayGroup<'a> {
    actress_name: &'a str,
    works: Vec<&'a ReportWork>,
}

/// Apply the display caps defensively so the text and keyboard stay bounded
/// even if a caller hands over more groups or works than the collector does.
fn select_display_groups(data: &ReportData) -> Vec<DisplayGroup<'_>> {
    let mut groups = Vec::new();
    let mut total = 0usize;
    for group in &data.groups {
        if total >= REPORT_MAX_HIGHLIGHT_WORKS {
            break;
        }
        let mut works = Vec::new();
        for work in &group.works {
            if works.len() >= REPORT_MAX_WORKS_PER_GROUP || total >= REPORT_MAX_HIGHLIGHT_WORKS {
                break;
            }
            works.push(work);
            total += 1;
        }
        if !works.is_empty() {
            groups.push(DisplayGroup {
                actress_name: &group.actress_name,
                works,
            });
        }
    }
    groups
}

fn escaped_name(name: &str, max_chars: usize) -> String {
    escape_html(&truncate_chars(name.trim(), max_chars))
}

fn display_id(work: &ReportWork, t: TranslateFn<'_>) -> String {
    let raw = work.av_id.trim();
    if raw.is_empty() {
        t("push_unknown", &[])
    } else {
        truncate_chars(raw, ID_MAX_CHARS)
    }
}

fn push_work_lines(lines: &mut Vec<String>, work: &ReportWork, t: TranslateFn<'_>) {
    let id = escape_html(&display_id(work, t));
    let mut line = format!("<code>{id}</code>");
    let date = truncate_chars(timefmt::fmt_date(Some(&work.date)).trim(), DATE_MAX_CHARS);
    if !date.is_empty() && date != UNKNOWN_DATE {
        line.push_str(&format!("  <i>{}</i>", escape_html(&date)));
    }
    let title = truncate_chars(work.title.trim(), TITLE_MAX_CHARS);
    if !title.is_empty() {
        line.push_str(&format!("  {}", escape_html(&title)));
    }
    lines.push(line);
    let resource = if work.magnet_count > 0 {
        t("report_magnets_ready", &[&work.magnet_count.to_string()])
    } else {
        t("report_magnets_none", &[])
    };
    lines.push(format!("<i>{resource}</i>"));
}

fn magnet_button(
    work: &ReportWork,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> InlineKeyboardButton {
    let label_id = display_id(work, t);
    InlineKeyboardButton::callback(
        t("search_magnet_for", &[&label_id]),
        callback.act_callback_data("magnet", &work.av_id),
    )
}

fn build_keyboard(
    groups: &[DisplayGroup<'_>],
    data: &ReportData,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> InlineKeyboardMarkup {
    let mut magnet_buttons: Vec<InlineKeyboardButton> = Vec::new();
    for group in groups {
        for work in &group.works {
            magnet_buttons.push(magnet_button(work, callback, t));
        }
    }
    if magnet_buttons.is_empty()
        && let Some(latest) = &data.latest_release
    {
        magnet_buttons.push(magnet_button(&latest.work, callback, t));
    }
    let mut rows: Vec<Vec<InlineKeyboardButton>> = magnet_buttons
        .chunks(2)
        .map(|chunk| chunk.to_vec())
        .collect();
    rows.push(vec![
        InlineKeyboardButton::callback(t("menu_favlatest", &[]), "hub:favlatest"),
        InlineKeyboardButton::callback(
            t("menu_favorites", &[]),
            nav::encode_nav("favlist", &[("page", "1"), ("sort", "date")]),
        ),
    ]);
    rows.push(vec![InlineKeyboardButton::callback(
        t("nav_menu", &[]),
        nav::encode_nav("menu", &[]),
    )]);
    InlineKeyboardMarkup::new(rows)
}

/// Render the 3-day favorites report into a rich HTML card and inline keyboard.
///
/// Every user/external string is trimmed, truncated with `truncate_chars` and
/// only then escaped, so the visible text stays well below Telegram's
/// 4096-character limit even for adversarial input. Telegram counts
/// characters after entities parsing, so `&amp;` expansion does not count
/// against that limit.
pub fn format_report(
    data: &ReportData,
    callback: &CallbackStore,
    t: TranslateFn<'_>,
) -> (String, InlineKeyboardMarkup) {
    let groups = select_display_groups(data);
    let total_text = data.total_favorites.to_string();
    let range_start = escape_html(&truncate_chars(data.range_start.trim(), RANGE_MAX_CHARS));
    let range_end = escape_html(&truncate_chars(data.range_end.trim(), RANGE_MAX_CHARS));

    let mut blocks: Vec<String> = vec![
        rich_title(&t("report_title", &[])),
        rich_para(&format!(
            "<i>{}</i>",
            t("report_subtitle", &[&range_start, &range_end, &total_text])
        )),
    ];
    let mut footers: Vec<String> = Vec::new();

    let all_unavailable = groups.is_empty() && data.quiet_names.is_empty() && data.unavailable > 0;

    if !groups.is_empty() {
        blocks.push(rich_heading(&format!(
            "{}  <i>{}</i>",
            t("report_recent_heading", &[]),
            t(
                "report_recent_summary",
                &[
                    &data.recent_total.to_string(),
                    &data.recent_actresses.to_string(),
                ]
            )
        )));
        for (index, group) in groups.iter().enumerate() {
            let mut group_body = format!(
                "<b>{:02}</b>  <b>{}</b>",
                index + 1,
                escaped_name(group.actress_name, ACTRESS_NAME_MAX_CHARS)
            );
            let mut lines = Vec::new();
            for work in &group.works {
                push_work_lines(&mut lines, work, t);
            }
            for line in lines {
                group_body.push_str("<br>");
                group_body.push_str(&line);
            }
            blocks.push(rich_para(&group_body));
        }
        if data.omitted_recent > 0 {
            footers.push(t(
                "report_omitted_recent",
                &[&data.omitted_recent.to_string()],
            ));
        }
    } else {
        blocks.push(rich_heading(&format!(
            "{}  <i>{}</i>",
            t("report_recent_heading", &[]),
            t("report_none", &[])
        )));
        if let Some(latest) = &data.latest_release {
            if !all_unavailable {
                blocks.push(rich_para(&t("report_recent_empty", &[])));
            }
            blocks.push(rich_heading(&format!(
                "{}  {}",
                t("report_latest_label", &[]),
                escaped_name(&latest.actress_name, ACTRESS_NAME_MAX_CHARS)
            )));
            let mut lines = Vec::new();
            push_work_lines(&mut lines, &latest.work, t);
            blocks.push(rich_para(&lines.join("<br>")));
        } else if all_unavailable {
            blocks.push(rich_para(&t("report_unavailable_all", &[])));
        } else {
            blocks.push(rich_para(&t("report_recent_empty", &[])));
        }
    }

    if !data.quiet_names.is_empty() {
        blocks.push(rich_heading(&format!(
            "{}  <i>{}</i>",
            t(
                "report_others_heading",
                &[&data.quiet_names.len().to_string()]
            ),
            t("report_no_new_works", &[])
        )));
        let mut names: Vec<String> = data
            .quiet_names
            .iter()
            .take(QUIET_NAMES_MAX)
            .map(|name| escaped_name(name, QUIET_NAME_MAX_CHARS))
            .collect();
        let remaining = data.quiet_names.len().saturating_sub(QUIET_NAMES_MAX);
        if remaining > 0 {
            names.push(t("report_others_more", &[&remaining.to_string()]));
        }
        blocks.push(rich_para(&names.join(" · ")));
    }

    if data.unavailable > 0 && !all_unavailable {
        footers.push(t("report_unavailable", &[&data.unavailable.to_string()]));
    }
    if data.total_favorites > data.checked_favorites {
        footers.push(t(
            "report_scope_note",
            &[
                &data.checked_favorites.to_string(),
                &data.total_favorites.to_string(),
            ],
        ));
    }
    if !footers.is_empty() {
        blocks.push(rich_footer(&footers.join("<br>")));
    }

    let text = join_blocks(&blocks);
    let keyboard = build_keyboard(&groups, data, callback, t);
    (text, keyboard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::i18n::I18nService;

    fn make_store() -> (tempfile::TempDir, CallbackStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = CallbackStore::new(604_800, dir.path().join("callbacks.json")).unwrap();
        (dir, store)
    }

    fn translator(i18n: &I18nService) -> impl Fn(&str, &[&str]) -> String + '_ {
        move |key, args| i18n.tf(key, "zh_CN", args)
    }

    fn work(id: &str, date: &str, title: &str, magnet_count: i64) -> ReportWork {
        ReportWork {
            av_id: id.to_string(),
            title: title.to_string(),
            date: date.to_string(),
            magnet_count,
        }
    }

    fn base_data() -> ReportData {
        ReportData {
            total_favorites: 8,
            checked_favorites: 8,
            range_start: "12-19".to_string(),
            range_end: "12-22".to_string(),
            ..Default::default()
        }
    }

    fn magnet_payload(button: &InlineKeyboardButton) -> String {
        button
            .callback_data
            .as_deref()
            .expect("callback data")
            .strip_prefix("act:")
            .expect("act prefix")
            .to_string()
    }

    /// Telegram counts characters after entities parsing. Blank-line Rich
    /// blocks (`</h3>`, `</h4>`, `</p>`, `</footer>`) become two line breaks,
    /// `<br>` a single line break, other Rich tag names are dropped while
    /// their parentheses are kept (conservative: real rendering shows less
    /// text), basic HTML tags (`<b>`, `<code>`, `<i>`) disappear, entities are
    /// unescaped and surrounding whitespace is trimmed. Raw HTML can be longer
    /// because `&`/`<` expand when escaped, which does not count against the
    /// 4096-character limit.
    fn visible_text(html: &str) -> String {
        const RICH_BLOCKS: [(&str, &str); 8] = [
            ("<h3>", "h3"),
            ("</h3>", "\n\n"),
            ("<h4>", "h4"),
            ("</h4>", "\n\n"),
            ("<p>", "p"),
            ("</p>", "\n\n"),
            ("<footer>", "footer"),
            ("</footer>", "\n\n"),
        ];
        let mut visible = String::new();
        let mut i = 0usize;
        while i < html.len() {
            let rest = &html[i..];
            if rest.starts_with("<br>") {
                visible.push('\n');
                i += 4;
                continue;
            }
            if let Some((tag, replacement)) =
                RICH_BLOCKS.iter().find(|(tag, _)| rest.starts_with(tag))
            {
                visible.push_str(replacement);
                i += tag.len();
                continue;
            }
            if rest.starts_with("</code>") {
                i += 7;
                continue;
            }
            if rest.starts_with("<code>") {
                visible.push_str("code");
                i += 6;
                continue;
            }
            if rest.starts_with("<b>") || rest.starts_with("<i>") {
                i += 3;
                continue;
            }
            if rest.starts_with("</b>") || rest.starts_with("</i>") {
                i += 4;
                continue;
            }
            let ch = rest.chars().next().unwrap();
            visible.push(ch);
            i += ch.len_utf8();
        }
        // Unescape in this order so `&amp;lt;` stays the literal text `&lt;`.
        visible
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
            .trim()
            .to_string()
    }

    fn visible_text_len(html: &str) -> usize {
        visible_text(html).chars().count()
    }

    #[test]
    fn full_recent_report_renders_groups_counts_magnets_and_keyboard() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let mut data = base_data();
        data.recent_total = 3;
        data.recent_actresses = 2;
        data.groups = vec![
            ReportGroup {
                actress_name: "三上悠亜".to_string(),
                works: vec![
                    work("SSIS-001", "2026-12-21", "New Work One", 3),
                    work("SSIS-002", "2026-12-20", "New Work Two", 0),
                ],
            },
            ReportGroup {
                actress_name: "河北彩花".to_string(),
                works: vec![work("SSIS-003", "2026-12-22", "New Work Three", 0)],
            },
        ];
        data.quiet_names = [
            "Actress E",
            "Actress F",
            "Actress G",
            "Actress H",
            "Actress I",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        data.unavailable = 1;

        let (text, kb) = format_report(&data, &store, &t);
        let expected = [
            "<h3>3 日收藏报告</h3>",
            "",
            "<p><i>12-19 → 12-22 · 收藏 8 位</i></p>",
            "",
            "<h4>本期新作  <i>3 部新作 · 2 位女优</i></h4>",
            "",
            "<p><b>01</b>  <b>三上悠亜</b><br><code>SSIS-001</code>  <i>2026-12-21</i>  New Work One<br><i>磁力 3 个</i><br><code>SSIS-002</code>  <i>2026-12-20</i>  New Work Two<br><i>磁力待补</i></p>",
            "",
            "<p><b>02</b>  <b>河北彩花</b><br><code>SSIS-003</code>  <i>2026-12-22</i>  New Work Three<br><i>磁力待补</i></p>",
            "",
            "<h4>其余 5 位收藏  <i>暂无新作</i></h4>",
            "",
            "<p>Actress E · Actress F · Actress G · Actress H · Actress I</p>",
            "",
            "<footer>另有 1 位暂未查到最新作品。</footer>",
        ]
        .join("\n");
        assert_eq!(text, expected);

        assert_eq!(kb.inline_keyboard.len(), 4);
        assert_eq!(kb.inline_keyboard[0].len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "磁力 SSIS-001");
        assert_eq!(kb.inline_keyboard[0][1].text, "磁力 SSIS-002");
        assert_eq!(kb.inline_keyboard[1].len(), 1);
        assert_eq!(kb.inline_keyboard[1][0].text, "磁力 SSIS-003");
        for (button, expected_id) in [
            (&kb.inline_keyboard[0][0], "SSIS-001"),
            (&kb.inline_keyboard[0][1], "SSIS-002"),
            (&kb.inline_keyboard[1][0], "SSIS-003"),
        ] {
            let token = magnet_payload(button);
            assert_eq!(
                store.resolve_callback("magnet", &token, false).as_deref(),
                Some(expected_id)
            );
        }
        assert_eq!(kb.inline_keyboard[2][0].text, "收藏新作");
        assert_eq!(
            kb.inline_keyboard[2][0].callback_data.as_deref(),
            Some("hub:favlatest")
        );
        assert_eq!(kb.inline_keyboard[2][1].text, "我的收藏");
        assert_eq!(
            kb.inline_keyboard[2][1].callback_data.as_deref(),
            Some("nav:page:favlist:page:1:sort:date")
        );
        assert_eq!(kb.inline_keyboard[3].len(), 1);
        assert_eq!(kb.inline_keyboard[3][0].text, "主菜单");
        assert_eq!(
            kb.inline_keyboard[3][0].callback_data.as_deref(),
            Some("nav:page:menu")
        );
    }

    #[test]
    fn quiet_fallback_renders_latest_release_and_quiet_names() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let data = ReportData {
            total_favorites: 3,
            checked_favorites: 3,
            range_start: "12-19".to_string(),
            range_end: "12-22".to_string(),
            recent_total: 0,
            recent_actresses: 0,
            groups: Vec::new(),
            omitted_recent: 0,
            quiet_names: vec![
                "Actress C".to_string(),
                "Actress A".to_string(),
                "Actress B".to_string(),
            ],
            unavailable: 0,
            latest_release: Some(ReportLatest {
                actress_name: "Actress C".to_string(),
                work: work("SSIS-010", "2026-12-10", "Latest Work", 2),
            }),
        };
        let (text, kb) = format_report(&data, &store, &t);
        let expected = [
            "<h3>3 日收藏报告</h3>",
            "",
            "<p><i>12-19 → 12-22 · 收藏 3 位</i></p>",
            "",
            "<h4>本期新作  <i>暂无</i></h4>",
            "",
            "<p>近 3 日没有收藏女优上架新作。</p>",
            "",
            "<h4>最近作品  Actress C</h4>",
            "",
            "<p><code>SSIS-010</code>  <i>2026-12-10</i>  Latest Work<br><i>磁力 2 个</i></p>",
            "",
            "<h4>其余 3 位收藏  <i>暂无新作</i></h4>",
            "",
            "<p>Actress C · Actress A · Actress B</p>",
        ]
        .join("\n");
        assert_eq!(text, expected);

        assert_eq!(kb.inline_keyboard.len(), 3);
        assert_eq!(kb.inline_keyboard[0].len(), 1);
        assert_eq!(kb.inline_keyboard[0][0].text, "磁力 SSIS-010");
        let token = magnet_payload(&kb.inline_keyboard[0][0]);
        assert_eq!(
            store.resolve_callback("magnet", &token, false).as_deref(),
            Some("SSIS-010")
        );
        assert_eq!(kb.inline_keyboard[1][0].text, "收藏新作");
        assert_eq!(kb.inline_keyboard[2][0].text, "主菜单");
    }

    #[test]
    fn all_unavailable_uses_single_state_paragraph() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let data = ReportData {
            total_favorites: 3,
            checked_favorites: 3,
            range_start: "12-19".to_string(),
            range_end: "12-22".to_string(),
            recent_total: 0,
            recent_actresses: 0,
            groups: Vec::new(),
            omitted_recent: 0,
            quiet_names: Vec::new(),
            unavailable: 3,
            latest_release: None,
        };
        let (text, kb) = format_report(&data, &store, &t);
        let expected = [
            "<h3>3 日收藏报告</h3>",
            "",
            "<p><i>12-19 → 12-22 · 收藏 3 位</i></p>",
            "",
            "<h4>本期新作  <i>暂无</i></h4>",
            "",
            "<p>暂时无法获取收藏女优的最新作品，请稍后重试，或直接打开「收藏新作」。</p>",
        ]
        .join("\n");
        assert_eq!(text, expected);
        assert!(!text.contains("近 3 日没有"));
        assert!(!text.contains("另有 3 位"));
        assert_eq!(kb.inline_keyboard.len(), 2);
        assert_eq!(kb.inline_keyboard[0][0].text, "收藏新作");
        assert_eq!(kb.inline_keyboard[0][1].text, "我的收藏");
        assert_eq!(kb.inline_keyboard[1][0].text, "主菜单");
    }

    #[test]
    fn omitted_scope_and_unavailable_notes_keep_order() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let mut data = base_data();
        data.total_favorites = 60;
        data.checked_favorites = 50;
        data.recent_total = 6;
        data.recent_actresses = 1;
        data.groups = vec![ReportGroup {
            actress_name: "Actress A".to_string(),
            works: vec![work("SSIS-001", "2026-12-20", "Only Listed", 1)],
        }];
        data.omitted_recent = 5;
        data.quiet_names = vec!["Quiet A".to_string(), "Quiet B".to_string()];
        data.unavailable = 2;

        let (text, _) = format_report(&data, &store, &t);
        let quiet = text.find("<h4>其余 2 位收藏").expect("quiet heading");
        let footer = text.find("<footer>").expect("footer block");
        assert!(quiet < footer);
        let omitted = text
            .find("另有 5 部新作未列出，点「收藏新作」查看全部。")
            .expect("omitted note");
        let unavailable = text
            .find("另有 2 位暂未查到最新作品。")
            .expect("unavailable note");
        let scope = text
            .find("本次统计最近收藏的 50 位（共 60 位）。")
            .expect("scope note");
        assert!(footer <= omitted && omitted < unavailable && unavailable < scope);
        assert!(text.ends_with(
            "<footer>另有 5 部新作未列出，点「收藏新作」查看全部。<br>另有 2 位暂未查到最新作品。<br>本次统计最近收藏的 50 位（共 60 位）。</footer>"
        ));
        assert_eq!(text.matches("<footer>").count(), 1);
        assert!(text.contains(
            "<h4>其余 2 位收藏  <i>暂无新作</i></h4>\n\n<p>Quiet A · Quiet B</p>\n\n<footer>另有 5 部新作未列出"
        ));
        assert!(!text.contains("〔"));

        // Omitted note only applies when at least one work is highlighted.
        let mut no_groups = data.clone();
        no_groups.groups.clear();
        no_groups.quiet_names.clear();
        no_groups.unavailable = 0;
        no_groups.latest_release = Some(ReportLatest {
            actress_name: "Actress A".to_string(),
            work: work("SSIS-001", "2026-12-20", "Latest", 1),
        });
        let (fallback, _) = format_report(&no_groups, &store, &t);
        assert!(!fallback.contains("未列出"));
        assert!(
            fallback
                .contains("<h4>本期新作  <i>暂无</i></h4>\n\n<p>近 3 日没有收藏女优上架新作。</p>")
        );
        assert!(fallback.contains("<h4>最近作品  Actress A</h4>"));
        assert!(fallback.contains("<footer>本次统计最近收藏的 50 位（共 60 位）。</footer>"));
    }

    #[test]
    fn user_text_is_truncated_then_escaped() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let raw_name = "<b>A&B</b>".repeat(8);
        let raw_id = "ID<&>".repeat(10);
        let raw_title = "<script>alert(1)</script> & ".repeat(4);
        let raw_date = "2026-12-20-broken-date";
        let quiet_raw = "<&>".repeat(10);

        let truncated_name = truncate_chars(raw_name.trim(), 24);
        let truncated_id = truncate_chars(raw_id.trim(), 24);
        let truncated_title = truncate_chars(raw_title.trim(), 48);
        let truncated_date = truncate_chars(raw_date.trim(), 16);
        let truncated_quiet = truncate_chars(quiet_raw.trim(), 16);
        assert_eq!(truncated_name.chars().count(), 24);
        assert!(truncated_name.ends_with('…'));
        assert_eq!(truncated_id.chars().count(), 24);
        assert_eq!(truncated_title.chars().count(), 48);
        assert_eq!(truncated_date.chars().count(), 16);
        assert_eq!(truncated_quiet.chars().count(), 16);

        let expected_name = escape_html(&truncated_name);
        let expected_id = escape_html(&truncated_id);
        let expected_title = escape_html(&truncated_title);
        let expected_date = escape_html(&truncated_date);
        let expected_quiet = escape_html(&truncated_quiet);

        let data = ReportData {
            total_favorites: 1,
            checked_favorites: 1,
            range_start: "12-19".to_string(),
            range_end: "12-22".to_string(),
            recent_total: 1,
            recent_actresses: 1,
            groups: vec![ReportGroup {
                actress_name: raw_name,
                works: vec![work(&raw_id, raw_date, &raw_title, 1)],
            }],
            omitted_recent: 0,
            quiet_names: vec![quiet_raw],
            unavailable: 0,
            latest_release: None,
        };
        let (text, kb) = format_report(&data, &store, &t);
        assert!(!text.contains("<script>"));
        assert!(!text.contains("<b>A&B"));
        assert!(!text.contains("<&>"));
        assert!(text.contains(&format!("<p><b>01</b>  <b>{expected_name}</b><br>")));
        assert!(text.contains(&format!(
            "<code>{expected_id}</code>  <i>{expected_date}</i>  {expected_title}"
        )));
        assert!(text.contains(&format!(
            "<h4>其余 1 位收藏  <i>暂无新作</i></h4>\n\n<p>{expected_quiet}</p>"
        )));
        assert!(text.starts_with("<h3>3 日收藏报告</h3>"));
        // The button label uses the display-capped id; the callback keeps the
        // raw id so magnet lookup still works for long ids.
        assert_eq!(
            kb.inline_keyboard[0][0].text,
            format!("磁力 {truncated_id}")
        );
        let token = magnet_payload(&kb.inline_keyboard[0][0]);
        assert_eq!(
            store.resolve_callback("magnet", &token, false).as_deref(),
            Some(raw_id.as_str())
        );
    }

    #[test]
    fn empty_id_unknown_date_and_blank_title_are_omitted_safely() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let data = ReportData {
            total_favorites: 1,
            checked_favorites: 1,
            range_start: "12-19".to_string(),
            range_end: "12-22".to_string(),
            recent_total: 0,
            recent_actresses: 0,
            groups: Vec::new(),
            omitted_recent: 0,
            quiet_names: vec!["Actress A".to_string()],
            unavailable: 0,
            latest_release: Some(ReportLatest {
                actress_name: "Actress A".to_string(),
                work: work("", "未知", "   ", 0),
            }),
        };
        let (text, kb) = format_report(&data, &store, &t);
        assert!(
            text.contains("<p><code>未知</code><br><i>磁力待补</i></p>"),
            "work paragraph: {text}"
        );
        assert!(!text.contains("<i>未知</i>"));
        assert_eq!(kb.inline_keyboard[0].len(), 1);
        assert_eq!(kb.inline_keyboard[0][0].text, "磁力 未知");
        let token = magnet_payload(&kb.inline_keyboard[0][0]);
        assert_eq!(
            store.resolve_callback("magnet", &token, false).as_deref(),
            Some("")
        );
    }

    #[test]
    fn keyboard_caps_works_at_eight_and_two_per_row() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);

        // Five groups of two works: the formatter keeps only the first four
        // groups (eight works) and lays magnets out two per row.
        let mut data = base_data();
        data.recent_total = 10;
        data.recent_actresses = 5;
        data.groups = (1..=5)
            .map(|group| ReportGroup {
                actress_name: format!("Actress {group}"),
                works: vec![
                    work(&format!("W{group}-1"), "2026-12-21", "Title 1", 1),
                    work(&format!("W{group}-2"), "2026-12-20", "Title 2", 1),
                ],
            })
            .collect();
        let (text, kb) = format_report(&data, &store, &t);
        assert!(text.contains("<b>04</b>"));
        assert!(!text.contains("<b>05</b>"));
        assert!(text.contains("<h4>本期新作  <i>10 部新作 · 5 位女优</i></h4>"));
        assert_eq!(kb.inline_keyboard.len(), 6);
        for row in &kb.inline_keyboard[..4] {
            assert_eq!(row.len(), 2);
        }
        assert_eq!(kb.inline_keyboard[4].len(), 2);
        assert_eq!(kb.inline_keyboard[4][0].text, "收藏新作");
        assert_eq!(kb.inline_keyboard[5].len(), 1);
        assert_eq!(kb.inline_keyboard[5][0].text, "主菜单");
        let expected_ids = [
            "W1-1", "W1-2", "W2-1", "W2-2", "W3-1", "W3-2", "W4-1", "W4-2",
        ];
        for (index, expected_id) in expected_ids.iter().enumerate() {
            let button = &kb.inline_keyboard[index / 2][index % 2];
            assert_eq!(button.text, format!("磁力 {expected_id}"));
            let token = magnet_payload(button);
            assert_eq!(
                store.resolve_callback("magnet", &token, false).as_deref(),
                Some(*expected_id)
            );
        }

        // Odd count: the last magnet row holds a single button.
        let mut odd = base_data();
        odd.recent_total = 3;
        odd.recent_actresses = 2;
        odd.groups = vec![
            ReportGroup {
                actress_name: "Actress A".to_string(),
                works: vec![
                    work("A-1", "2026-12-21", "Title A1", 1),
                    work("A-2", "2026-12-20", "Title A2", 1),
                ],
            },
            ReportGroup {
                actress_name: "Actress B".to_string(),
                works: vec![work("B-1", "2026-12-21", "Title B1", 1)],
            },
        ];
        let (_, odd_kb) = format_report(&odd, &store, &t);
        assert_eq!(odd_kb.inline_keyboard.len(), 4);
        assert_eq!(odd_kb.inline_keyboard[0].len(), 2);
        assert_eq!(odd_kb.inline_keyboard[1].len(), 1);
        assert_eq!(odd_kb.inline_keyboard[1][0].text, "磁力 B-1");

        // At most two works per group are rendered even if a caller passes more.
        let mut solo = base_data();
        solo.recent_total = 3;
        solo.recent_actresses = 1;
        solo.groups = vec![ReportGroup {
            actress_name: "Solo".to_string(),
            works: vec![
                work("S-1", "2026-12-21", "Title 1", 1),
                work("S-2", "2026-12-20", "Title 2", 1),
                work("S-3", "2026-12-19", "Title 3", 1),
            ],
        }];
        let (solo_text, solo_kb) = format_report(&solo, &store, &t);
        assert!(solo_text.contains("S-1") && solo_text.contains("S-2"));
        assert_eq!(solo_text.matches("<p><b>0").count(), 1);
        assert!(!solo_text.contains("S-3"));
        assert_eq!(solo_kb.inline_keyboard.len(), 3);
        assert_eq!(solo_kb.inline_keyboard[0].len(), 2);
    }

    #[test]
    fn worst_case_adversarial_content_stays_under_telegram_limit() {
        let (_dir, store) = make_store();
        let i18n = I18nService::new("zh_CN");
        let t = translator(&i18n);
        let heavy_name = "<&>".repeat(16);
        let heavy_id = "&<>".repeat(20);
        let heavy_title = "<&>".repeat(40);
        let heavy_quiet = "<&>".repeat(20);
        let groups: Vec<ReportGroup> = (0..8)
            .map(|index| ReportGroup {
                actress_name: format!("{index}{heavy_name}"),
                works: vec![work(
                    &format!("{index}{heavy_id}"),
                    "2026-12-20-broken-date",
                    &format!("{index}{heavy_title}"),
                    12_345,
                )],
            })
            .collect();
        let quiet_names: Vec<String> = (0..50)
            .map(|index| format!("{index}{heavy_quiet}"))
            .collect();
        let data = ReportData {
            total_favorites: 120,
            checked_favorites: 50,
            range_start: "12-19".to_string(),
            range_end: "12-22".to_string(),
            recent_total: 999,
            recent_actresses: 50,
            groups,
            omitted_recent: 991,
            quiet_names,
            unavailable: 7,
            latest_release: None,
        };
        let (text, kb) = format_report(&data, &store, &t);
        let visible = visible_text_len(&text);
        assert!(
            visible < 4096,
            "visible report length {visible} must stay under Telegram's 4096 limit"
        );
        // Sanity: header and both rich headings are in the count.
        assert!(text.starts_with("<h3>") && text.contains("<h4>"));
        let rendered_len = visible_text_len(&text);
        assert_eq!(rendered_len, visible);
        assert!(text.starts_with("<h3>"));
        assert!(text.ends_with("</footer>"));
        assert_eq!(text.matches("<footer>").count(), 1);
        // Raw HTML is longer because every `&`/`<` expands when escaped, but
        // the parsed (visible) text is what Telegram counts.
        assert!(text.contains("&lt;") && text.contains("&amp;") && text.contains("&gt;"));
        assert!(!text.contains("<&>"));
        assert!(text.contains("…等 38 位"));
        assert!(text.contains("另有 991 部新作未列出"));
        assert!(text.contains("本次统计最近收藏的 50 位（共 120 位）。"));
        assert_eq!(kb.inline_keyboard.len(), 6);
        for row in &kb.inline_keyboard[..4] {
            assert_eq!(row.len(), 2);
        }

        // Same bound for the quiet fallback with the latest work line.
        let mut fallback = data.clone();
        fallback.groups.clear();
        fallback.recent_total = 0;
        fallback.recent_actresses = 0;
        fallback.omitted_recent = 0;
        fallback.latest_release = Some(ReportLatest {
            actress_name: heavy_name,
            work: work(&heavy_id, "2026-12-20-broken-date", &heavy_title, 7),
        });
        let (fallback_text, fallback_kb) = format_report(&fallback, &store, &t);
        let fallback_visible = visible_text_len(&fallback_text);
        assert!(
            fallback_visible < 4096,
            "visible fallback length {fallback_visible} must stay under Telegram's 4096 limit"
        );

        assert_eq!(fallback_kb.inline_keyboard.len(), 3);
        assert_eq!(fallback_kb.inline_keyboard[0].len(), 1);
    }
}
