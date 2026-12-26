use crate::app::AppState;
use crate::formatters::report::{
    REPORT_MAX_HIGHLIGHT_WORKS, REPORT_MAX_WORKS_PER_GROUP, ReportData, ReportGroup, ReportLatest,
    ReportWork, format_report,
};
use crate::formatters::ui::TranslateFn;
use crate::handlers::common::make_translator;
use crate::models::{ActressProfile, MergedWork};
use crate::util::quiet_hours;
use crate::util::timefmt;
use chrono::{Duration, NaiveDate};
use futures_util::future::join_all;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

const MAX_CONCURRENT_QUERIES: usize = 5;
const REPORT_INTERVAL_SECONDS: i64 = 3 * 86400;
const REPORT_STAT_KEY: &str = "favorites_report_at";
const REPORT_WINDOW_DAYS: i64 = 3;
pub const REPORT_MAX_FAVORITES: i64 = 50;

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Reporting window: `today - 3 days` through `today`, inclusive. The extra
/// boundary day overlaps the previous cycle so no release slips between runs.
pub fn report_window(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    (today - Duration::days(REPORT_WINDOW_DAYS), today)
}

fn parse_work_date(value: &str) -> Option<NaiveDate> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

/// A work is recent only when `date` parses as a calendar date inside the
/// inclusive window; empty, unknown, future and out-of-range dates are not.
pub fn is_recent_work_date(date: &str, start: NaiveDate, end: NaiveDate) -> bool {
    parse_work_date(date).is_some_and(|parsed| parsed >= start && parsed <= end)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FeedCandidate {
    av_id: String,
    title: String,
    date: String,
}

impl FeedCandidate {
    fn from_work(work: &MergedWork) -> Self {
        Self {
            av_id: work.id.clone(),
            title: work.title.clone(),
            date: work.date.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FavoriteFeed {
    actress_name: String,
    recent: Vec<FeedCandidate>,
    latest: Option<FeedCandidate>,
}

/// Pick the newest work: the latest parseable date wins, unknown dates sort
/// last, ties keep the earlier entry, and if none parse the first one wins.
fn newest_work(works: &[MergedWork]) -> Option<&MergedWork> {
    let mut best: Option<&MergedWork> = None;
    let mut best_date: Option<NaiveDate> = None;
    for work in works {
        let date = parse_work_date(&work.date);
        match best {
            None => {
                best = Some(work);
                best_date = date;
            }
            Some(_) => match (date, best_date) {
                (Some(candidate), Some(current)) if candidate > current => {
                    best = Some(work);
                    best_date = Some(candidate);
                }
                (Some(_), None) => {
                    best = Some(work);
                    best_date = date;
                }
                _ => {}
            },
        }
    }
    best
}

/// Classify one checked favorite: recent works sorted newest first, or a quiet
/// favorite keeping its newest work as the latest-release candidate. `None`
/// means the profile was unavailable (not found or no latest works).
fn classify_favorite(
    actress_name: &str,
    profile: &ActressProfile,
    start: NaiveDate,
    end: NaiveDate,
) -> Option<FavoriteFeed> {
    if !profile.found {
        return None;
    }
    let works = profile.latest_works.as_deref().unwrap_or(&[]);
    if works.is_empty() {
        return None;
    }
    let mut recent: Vec<FeedCandidate> = works
        .iter()
        .filter(|work| is_recent_work_date(&work.date, start, end))
        .map(FeedCandidate::from_work)
        .collect();
    recent.sort_by(|left, right| {
        let left_date = parse_work_date(&left.date).unwrap_or(NaiveDate::MIN);
        let right_date = parse_work_date(&right.date).unwrap_or(NaiveDate::MIN);
        right_date.cmp(&left_date)
    });
    let latest = newest_work(works).map(FeedCandidate::from_work);
    Some(FavoriteFeed {
        actress_name: actress_name.to_string(),
        recent,
        latest,
    })
}

fn update_latest_release(
    current: &mut Option<(String, FeedCandidate)>,
    actress_name: &str,
    candidate: &FeedCandidate,
) {
    let replace = match current {
        None => true,
        Some((_, existing)) => match (
            parse_work_date(&candidate.date),
            parse_work_date(&existing.date),
        ) {
            (Some(candidate_date), Some(existing_date)) => candidate_date > existing_date,
            (Some(_), None) => true,
            _ => false,
        },
    };
    if replace {
        *current = Some((actress_name.to_string(), candidate.clone()));
    }
}

fn to_report_work(candidate: &FeedCandidate) -> ReportWork {
    ReportWork {
        av_id: candidate.av_id.clone(),
        title: candidate.title.clone(),
        date: candidate.date.clone(),
        magnet_count: 0,
    }
}

/// Turn per-favorite classification into the bounded report skeleton. Magnet
/// counts are filled in afterwards for highlighted works (or the fallback).
fn assemble_report(
    outcomes: &[Option<FavoriteFeed>],
    total_favorites: usize,
    start: NaiveDate,
    end: NaiveDate,
) -> ReportData {
    let mut recent_total = 0usize;
    let mut recent_actresses = 0usize;
    let mut quiet_names: Vec<String> = Vec::new();
    let mut unavailable = 0usize;
    let mut recent_groups: Vec<(&str, &[FeedCandidate])> = Vec::new();
    let mut latest_candidate: Option<(String, FeedCandidate)> = None;

    for outcome in outcomes {
        let Some(feed) = outcome else {
            unavailable += 1;
            continue;
        };
        if let Some(latest) = &feed.latest {
            update_latest_release(&mut latest_candidate, &feed.actress_name, latest);
        }
        if feed.recent.is_empty() {
            quiet_names.push(feed.actress_name.clone());
        } else {
            recent_total += feed.recent.len();
            recent_actresses += 1;
            recent_groups.push((feed.actress_name.as_str(), feed.recent.as_slice()));
        }
    }

    // Newest recent work first; stable sort keeps favorite order on ties.
    recent_groups.sort_by(|left, right| {
        let left_date = left
            .1
            .iter()
            .filter_map(|work| parse_work_date(&work.date))
            .max();
        let right_date = right
            .1
            .iter()
            .filter_map(|work| parse_work_date(&work.date))
            .max();
        right_date.cmp(&left_date)
    });

    let mut groups: Vec<ReportGroup> = Vec::new();
    let mut highlighted = 0usize;
    for (actress_name, works) in recent_groups {
        if highlighted >= REPORT_MAX_HIGHLIGHT_WORKS {
            break;
        }
        let mut selected = Vec::new();
        for candidate in works.iter().take(REPORT_MAX_WORKS_PER_GROUP) {
            if highlighted >= REPORT_MAX_HIGHLIGHT_WORKS {
                break;
            }
            selected.push(to_report_work(candidate));
            highlighted += 1;
        }
        if !selected.is_empty() {
            groups.push(ReportGroup {
                actress_name: actress_name.to_string(),
                works: selected,
            });
        }
    }

    let latest_release = latest_candidate.map(|(actress_name, candidate)| ReportLatest {
        actress_name,
        work: to_report_work(&candidate),
    });

    ReportData {
        total_favorites,
        checked_favorites: outcomes.len(),
        range_start: start.format("%m-%d").to_string(),
        range_end: end.format("%m-%d").to_string(),
        recent_total,
        recent_actresses,
        groups,
        omitted_recent: recent_total.saturating_sub(highlighted),
        quiet_names,
        unavailable,
        latest_release,
    }
}

async fn magnet_count_for(state: &Arc<AppState>, semaphore: &Arc<Semaphore>, av_id: &str) -> i64 {
    let av_id = av_id.trim();
    if av_id.is_empty() {
        return 0;
    }
    let _permit = semaphore.acquire().await;
    let meta = state.service.get_av_meta(av_id).await;
    meta.magnets.len() as i64
}

/// Query JavBus metadata only for works that actually appear in the message:
/// every highlighted work, or the single latest-release fallback when nothing
/// is highlighted. Each external call takes one semaphore permit.
async fn fill_magnet_counts(
    state: &Arc<AppState>,
    semaphore: &Arc<Semaphore>,
    data: &mut ReportData,
) {
    if data.groups.is_empty() {
        if let Some(latest) = data.latest_release.as_mut() {
            let av_id = latest.work.av_id.clone();
            latest.work.magnet_count = magnet_count_for(state, semaphore, &av_id).await;
        }
        return;
    }
    for group in &mut data.groups {
        for work in &mut group.works {
            let av_id = work.av_id.clone();
            work.magnet_count = magnet_count_for(state, semaphore, &av_id).await;
        }
    }
}

pub async fn check_and_send_report(state: &Arc<AppState>) {
    if !state.config.push_enabled_global {
        return;
    }
    let last_report_at = state.favorites.get_stat(REPORT_STAT_KEY).await;
    if let Some(last) = last_report_at
        && now_unix() - last < REPORT_INTERVAL_SECONDS
    {
        return;
    }
    if quiet_hours::quiet_now(&state.config, None) {
        tracing::debug!("安静时段，3 日报告顺延");
        return;
    }
    tracing::info!("开始生成 3 日收藏报告");
    // 3 日收藏报告同样属于推送，必须遵循用户的推送开关。
    let user_ids = state.favorites.get_users_with_push_enabled().await;
    if user_ids.is_empty() {
        return;
    }

    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_QUERIES));
    let (window_start, window_end) = report_window(timefmt::now_local_date());
    let futures = user_ids.into_iter().map(|user_id| {
        let state = Arc::clone(state);
        let semaphore = Arc::clone(&semaphore);
        async move {
            if !state.config.allowed_user_ids.is_empty()
                && !state.config.allowed_user_ids.contains(&user_id)
            {
                return false;
            }
            let page = state
                .favorites
                .get_favorites(user_id, REPORT_MAX_FAVORITES, None)
                .await;
            let favorites = page.items;
            if favorites.is_empty() {
                return false;
            }

            let mut outcomes: Vec<Option<FavoriteFeed>> = Vec::with_capacity(favorites.len());
            for favorite in &favorites {
                let actress_name = favorite.actress_name.trim();
                if actress_name.is_empty() {
                    outcomes.push(None);
                    continue;
                }
                let profile = {
                    let _permit = semaphore.acquire().await;
                    state.service.query_profile_async(actress_name).await
                };
                outcomes.push(classify_favorite(
                    actress_name,
                    &profile,
                    window_start,
                    window_end,
                ));
            }
            let mut data = assemble_report(
                &outcomes,
                page.total.max(0) as usize,
                window_start,
                window_end,
            );
            fill_magnet_counts(&state, &semaphore, &mut data).await;

            let lang = state.favorites.get_user_language(user_id).await;
            let trans = make_translator(&state, &lang);
            let t: TranslateFn<'_> = &trans;
            let (text, keyboard) = format_report(&data, &state.callback, t);
            match state
                .telegram
                .send_message(user_id, &text, Some("HTML"), Some(&keyboard), true)
                .await
            {
                Ok(_) => {
                    let highlighted: usize =
                        data.groups.iter().map(|group| group.works.len()).sum();
                    tracing::info!(
                        "收藏报告已发送给用户 {user_id}: 收藏 {} 位，近 3 日新作 {} 部（{} 位女优），入列 {} 部，其余 {} 位，未查到 {} 位",
                        data.checked_favorites,
                        data.recent_total,
                        data.recent_actresses,
                        highlighted,
                        data.quiet_names.len(),
                        data.unavailable,
                    );
                    true
                }
                Err(err) => {
                    tracing::error!("发送收藏报告给用户 {user_id} 失败: {err}");
                    false
                }
            }
        }
    });
    let results = join_all(futures).await;
    let total = results.into_iter().filter(|sent| *sent).count();
    if total > 0 {
        tracing::info!("3 日收藏报告发送完成: {total} 位用户");
        state.favorites.set_stat(REPORT_STAT_KEY, now_unix()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(value: &str) -> NaiveDate {
        NaiveDate::parse_from_str(value, "%Y-%m-%d").expect("valid test date")
    }

    fn work(id: &str, date: &str) -> MergedWork {
        MergedWork {
            id: id.to_string(),
            title: format!("Title {id}"),
            date: date.to_string(),
            ..Default::default()
        }
    }

    fn profile(works: Vec<MergedWork>) -> ActressProfile {
        ActressProfile {
            found: true,
            latest_works: Some(works),
            ..Default::default()
        }
    }

    fn feed(
        name: &str,
        works: Vec<MergedWork>,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Option<FavoriteFeed> {
        classify_favorite(name, &profile(works), start, end)
    }

    #[test]
    fn report_window_starts_three_days_before_today() {
        let (start, end) = report_window(day("2026-12-22"));
        assert_eq!(start, day("2026-12-19"));
        assert_eq!(end, day("2026-12-22"));

        let (start, end) = report_window(day("2026-01-02"));
        assert_eq!(start, day("2025-12-30"));
        assert_eq!(end, day("2026-01-02"));
    }

    #[test]
    fn is_recent_work_date_accepts_only_inclusive_calendar_dates() {
        let (start, end) = report_window(day("2026-12-22"));
        for date in [
            "2026-12-19",
            "2026-12-20",
            "2026-12-21",
            "2026-12-22",
            " 2026-12-20 ",
        ] {
            assert!(
                is_recent_work_date(date, start, end),
                "expected recent: {date:?}"
            );
        }
        for date in [
            "",
            "   ",
            "未知",
            "2026-12-18",
            "2026-12-23",
            "2026-12-31",
            "2027-01-01",
            "2026/12/20",
            "not-a-date",
            "2026-13-01",
            "2026-12-32",
            "2026-12-20T00:00:00",
        ] {
            assert!(
                !is_recent_work_date(date, start, end),
                "expected not recent: {date:?}"
            );
        }
    }

    #[test]
    fn classify_favorite_separates_recent_works_from_quiet_latest() {
        let (start, end) = report_window(day("2026-12-22"));

        let recent = classify_favorite(
            "Recent Actress",
            &profile(vec![
                work("OLD", "2026-12-10"),
                work("A", "2026-12-20"),
                work("FUTURE", "2026-12-23"),
                work("B", "2026-12-21"),
                work("UNKNOWN", "未知"),
                work("C", "2026-12-19"),
            ]),
            start,
            end,
        )
        .expect("found profile");
        let recent_dates: Vec<&str> = recent
            .recent
            .iter()
            .map(|item| item.date.as_str())
            .collect();
        assert_eq!(recent_dates, vec!["2026-12-21", "2026-12-20", "2026-12-19"]);
        let recent_ids: Vec<&str> = recent
            .recent
            .iter()
            .map(|item| item.av_id.as_str())
            .collect();
        assert_eq!(recent_ids, vec!["B", "A", "C"]);
        // The latest-work fallback ignores the window and still prefers the
        // newest parseable date.
        assert_eq!(
            recent.latest.as_ref().map(|item| item.av_id.as_str()),
            Some("FUTURE")
        );

        let quiet = classify_favorite(
            "Quiet Actress",
            &profile(vec![
                work("OLDER", "2026-12-05"),
                work("NEWER", "2026-12-10"),
                work("UNKNOWN", "未知"),
            ]),
            start,
            end,
        )
        .expect("found profile");
        assert!(quiet.recent.is_empty());
        assert_eq!(
            quiet.latest.as_ref().map(|item| item.av_id.as_str()),
            Some("NEWER")
        );

        let unknown_only = classify_favorite(
            "Unknown Actress",
            &profile(vec![work("FIRST", "未知"), work("SECOND", "")]),
            start,
            end,
        )
        .expect("found profile");
        assert!(unknown_only.recent.is_empty());
        assert_eq!(
            unknown_only.latest.as_ref().map(|item| item.av_id.as_str()),
            Some("FIRST")
        );

        let not_found = ActressProfile::not_found("Nope", None);
        assert!(classify_favorite("Nope", &not_found, start, end).is_none());
        assert!(classify_favorite("Empty", &profile(Vec::new()), start, end).is_none());
        let no_works = ActressProfile {
            found: true,
            latest_works: None,
            ..Default::default()
        };
        assert!(classify_favorite("None", &no_works, start, end).is_none());
    }

    #[test]
    fn assemble_report_orders_groups_caps_highlights_and_counts_buckets() {
        let (start, end) = report_window(day("2026-12-22"));
        let outcomes = vec![
            feed(
                "Tie A",
                vec![
                    work("A1", "2026-12-21"),
                    work("A2", "2026-12-20"),
                    work("A3", "2026-12-19"),
                ],
                start,
                end,
            ),
            feed("Top", vec![work("T1", "2026-12-22")], start, end),
            feed("Tie B", vec![work("B1", "2026-12-21")], start, end),
            feed("Quiet", vec![work("Q1", "2026-12-10")], start, end),
            None,
            feed(
                "Overflow",
                vec![work("O1", "2026-12-20"), work("O2", "2026-12-20")],
                start,
                end,
            ),
        ];
        let data = assemble_report(&outcomes, 8, start, end);
        assert_eq!(data.total_favorites, 8);
        assert_eq!(data.checked_favorites, 6);
        assert_eq!(data.range_start, "12-19");
        assert_eq!(data.range_end, "12-22");
        assert_eq!(data.recent_total, 7);
        assert_eq!(data.recent_actresses, 4);
        assert_eq!(data.quiet_names, vec!["Quiet".to_string()]);
        assert_eq!(data.unavailable, 1);

        let group_names: Vec<&str> = data
            .groups
            .iter()
            .map(|group| group.actress_name.as_str())
            .collect();
        assert_eq!(group_names, vec!["Top", "Tie A", "Tie B", "Overflow"]);
        let ids = |group: usize| -> Vec<&str> {
            data.groups[group]
                .works
                .iter()
                .map(|work| work.av_id.as_str())
                .collect()
        };
        assert_eq!(ids(0), vec!["T1"]);
        assert_eq!(ids(1), vec!["A1", "A2"]);
        assert_eq!(ids(2), vec!["B1"]);
        assert_eq!(ids(3), vec!["O1", "O2"]);
        let highlighted: usize = data.groups.iter().map(|group| group.works.len()).sum();
        assert_eq!(highlighted, 6);
        assert_eq!(data.omitted_recent, 1);
        assert!(
            data.groups
                .iter()
                .flat_map(|group| &group.works)
                .all(|work| work.magnet_count == 0)
        );
        let latest = data.latest_release.expect("latest release tracked");
        assert_eq!(latest.actress_name, "Top");
        assert_eq!(latest.work.av_id, "T1");
    }

    #[test]
    fn assemble_report_keeps_eight_works_and_two_per_group() {
        let (start, end) = report_window(day("2026-12-22"));
        let outcomes: Vec<Option<FavoriteFeed>> = (0..5)
            .map(|index| {
                feed(
                    &format!("Actress {index}"),
                    vec![
                        work(&format!("W{index}-1"), "2026-12-20"),
                        work(&format!("W{index}-2"), "2026-12-20"),
                        work(&format!("W{index}-3"), "2026-12-19"),
                    ],
                    start,
                    end,
                )
            })
            .collect();
        let data = assemble_report(&outcomes, 5, start, end);
        assert_eq!(data.recent_total, 15);
        assert_eq!(data.recent_actresses, 5);
        assert_eq!(data.groups.len(), 4);
        assert_eq!(
            data.groups
                .iter()
                .map(|group| group.works.len())
                .sum::<usize>(),
            8
        );
        assert_eq!(data.omitted_recent, 7);
        let names: Vec<&str> = data
            .groups
            .iter()
            .map(|group| group.actress_name.as_str())
            .collect();
        assert_eq!(
            names,
            vec!["Actress 0", "Actress 1", "Actress 2", "Actress 3"]
        );
        let first_ids: Vec<&str> = data.groups[0]
            .works
            .iter()
            .map(|work| work.av_id.as_str())
            .collect();
        assert_eq!(first_ids, vec!["W0-1", "W0-2"]);
    }

    #[test]
    fn assemble_report_picks_latest_release_by_newest_parseable_date() {
        let (start, end) = report_window(day("2026-12-22"));
        let outcomes = vec![
            feed("Unknown First", vec![work("UF1", "未知")], start, end),
            feed(
                "Newest",
                vec![work("N2", "2026-12-10"), work("N1", "2026-12-15")],
                start,
                end,
            ),
            feed("Earlier", vec![work("E1", "2026-12-12")], start, end),
        ];
        let data = assemble_report(&outcomes, 3, start, end);
        assert!(data.groups.is_empty());
        assert_eq!(data.recent_total, 0);
        assert_eq!(data.recent_actresses, 0);
        assert_eq!(data.omitted_recent, 0);
        assert_eq!(
            data.quiet_names,
            vec![
                "Unknown First".to_string(),
                "Newest".to_string(),
                "Earlier".to_string(),
            ]
        );
        let latest = data.latest_release.expect("latest release");
        assert_eq!(latest.actress_name, "Newest");
        assert_eq!(latest.work.av_id, "N1");

        // No parseable date anywhere: the first found work wins.
        let outcomes = vec![
            None,
            feed(
                "Unknown A",
                vec![work("UA1", "未知"), work("UA2", "n/a")],
                start,
                end,
            ),
            feed("Unknown B", vec![work("UB1", "")], start, end),
        ];
        let data = assemble_report(&outcomes, 3, start, end);
        assert_eq!(data.unavailable, 1);
        assert_eq!(
            data.quiet_names,
            vec!["Unknown A".to_string(), "Unknown B".to_string()]
        );
        let latest = data.latest_release.expect("latest release");
        assert_eq!(latest.actress_name, "Unknown A");
        assert_eq!(latest.work.av_id, "UA1");
    }
}
