use crate::formatters::ui::{TranslateFn, join_blocks, section};
use crate::models::ActressProfile;
use crate::util::html::escape_html;
use chrono::{Datelike, NaiveDate};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;

static YEAR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:19|20)\d{2}").expect("valid year regex"));

fn take_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn compute_age(birth_date: &str, today: NaiveDate) -> Option<i64> {
    if birth_date.is_empty() {
        return None;
    }
    let born = NaiveDate::parse_from_str(birth_date.trim(), "%Y-%m-%d").ok()?;
    let mut age = today.year() - born.year();
    if (today.month(), today.day()) < (born.month(), born.day()) {
        age -= 1;
    }
    if (0..=100).contains(&age) {
        Some(age as i64)
    } else {
        None
    }
}

pub fn career_status(active_years: &str, today: NaiveDate) -> Option<&'static str> {
    if active_years.is_empty() {
        return None;
    }
    let years: Vec<i32> = YEAR_RE
        .find_iter(active_years)
        .filter_map(|m| m.as_str().parse::<i32>().ok())
        .collect();
    if years.len() >= 2
        && years
            .iter()
            .copied()
            .max()
            .is_some_and(|year| year < today.year())
    {
        Some("retired")
    } else {
        None
    }
}

pub fn debut_from_active_years(active_years: &str) -> String {
    match YEAR_RE.find(active_years) {
        Some(m) => format!("{}年", m.as_str()),
        None => String::new(),
    }
}

pub fn format_profile_detail(
    profile: &ActressProfile,
    t: TranslateFn<'_>,
    today: NaiveDate,
) -> Option<String> {
    if !profile.found {
        return None;
    }

    let extra = profile.extra_info.as_ref();
    let mut bio: Vec<String> = Vec::new();
    let mut basic: Vec<String> = Vec::new();
    let mut body: Vec<String> = Vec::new();
    let mut career: Vec<String> = Vec::new();
    let mut works: Vec<String> = Vec::new();
    let mut extra_details: Vec<String> = Vec::new();
    let mut cleaned_aliases: Vec<String> = Vec::new();

    let mut alias_values: Vec<&str> = Vec::new();
    if let Some(extra) = extra {
        alias_values.extend(extra.aliases.iter().map(|s| s.as_str()));
    }
    alias_values.extend(profile.aliases.iter().map(|s| s.as_str()));
    let mut seen_aliases: HashSet<String> = HashSet::new();
    for alias in alias_values {
        let cleaned_alias = alias.trim();
        if !cleaned_alias.is_empty() && seen_aliases.insert(cleaned_alias.to_lowercase()) {
            cleaned_aliases.push(cleaned_alias.to_string());
        }
    }

    if let Some(extra) = extra {
        let bio_text = extra.bio.trim();
        if !bio_text.is_empty() {
            let shown = if bio_text.chars().count() > 220 {
                format!("{}…", take_chars(bio_text, 219))
            } else {
                bio_text.to_string()
            };
            bio.push(escape_html(&shown));
        }

        let birth_date = extra.birth_date.trim();
        if let Some(age) = compute_age(birth_date, today) {
            basic.push(t(
                "detail_age",
                &[&age.to_string(), &escape_html(birth_date)],
            ));
        } else if !birth_date.is_empty() {
            basic.push(t("profile_birth", &[&escape_html(birth_date)]));
        }

        let nickname = extra.nickname.trim();
        if !nickname.is_empty() {
            basic.push(t("detail_nickname", &[&escape_html(nickname)]));
        }

        let birthplace = extra.birthplace.trim();
        if !birthplace.is_empty() {
            basic.push(t("detail_birthplace", &[&escape_html(birthplace)]));
        }

        let nationality = extra.nationality.trim();
        if !nationality.is_empty() {
            basic.push(t("detail_nationality", &[&escape_html(nationality)]));
        }

        let blood_type = extra.blood_type.trim();
        if !blood_type.is_empty() {
            basic.push(t("detail_blood_type", &[&escape_html(blood_type)]));
        }

        let height = extra.height.trim();
        if !height.is_empty() {
            body.push(t("profile_height", &[&escape_html(height)]));
        }
        let measurements = extra.measurements.trim();
        if !measurements.is_empty() {
            body.push(t("profile_measurements", &[&escape_html(measurements)]));
        }
        let cup = extra.cup.trim();
        if !cup.is_empty() {
            body.push(t("profile_cup", &[&escape_html(cup)]));
        }

        let occupation = extra.occupation.trim();
        if !occupation.is_empty() {
            career.push(t("detail_occupation", &[&escape_html(occupation)]));
        }
        let agency = extra.agency.trim();
        if !agency.is_empty() {
            career.push(t("detail_agency", &[&escape_html(agency)]));
        }
        let contract = extra.contract.trim();
        if !contract.is_empty() {
            career.push(t("detail_contract", &[&escape_html(contract)]));
        }

        let debut = if !extra.debut.trim().is_empty() {
            extra.debut.trim().to_string()
        } else {
            debut_from_active_years(&extra.active_years)
        };
        if !debut.is_empty() {
            career.push(t("detail_debut", &[&escape_html(&debut)]));
        }

        let active_years = extra.active_years.trim();
        if !active_years.is_empty() {
            career.push(t("detail_active_years", &[&escape_html(active_years)]));
        }

        if career_status(&extra.active_years, today).is_some() {
            let retired = t("detail_status_retired", &[]);
            career.push(t("detail_status", &[&retired]));
        }

        let genre = extra.genre.trim();
        if !genre.is_empty() {
            extra_details.push(t("detail_genre", &[&escape_html(genre)]));
        }
        let hobby = extra.hobby.trim();
        if !hobby.is_empty() {
            extra_details.push(t("detail_hobby", &[&escape_html(hobby)]));
        }
        let awards = extra.awards.trim();
        if !awards.is_empty() {
            extra_details.push(t("detail_awards", &[&escape_html(awards)]));
        }
    }

    let latest_works = profile.latest_works.as_deref().unwrap_or(&[]);
    let mut latest_date = String::new();
    for work in latest_works {
        let date = work.date.trim();
        if date.is_empty() || date == "未知" {
            continue;
        }
        if latest_date.is_empty() || date > latest_date.as_str() {
            latest_date = date.to_string();
        }
    }
    let mut latest_label_work: Option<&crate::models::MergedWork> = None;
    for work in latest_works {
        if work.title.trim().is_empty() {
            continue;
        }
        let replace = match latest_label_work {
            None => true,
            Some(current) => work.date.trim() > current.date.trim(),
        };
        if replace {
            latest_label_work = Some(work);
        }
    }
    let has_latest_title = latest_label_work.is_some();

    if let Some(count) = profile.work_count {
        if !latest_date.is_empty() && !has_latest_title {
            works.push(t(
                "detail_work_stats",
                &[&count.to_string(), &escape_html(&latest_date)],
            ));
        } else {
            works.push(t("detail_work_count_only", &[&count.to_string()]));
        }
    } else if !latest_date.is_empty() && !has_latest_title {
        works.push(t("detail_work_latest_only", &[&escape_html(&latest_date)]));
    }

    if let Some(work) = latest_label_work
        && !work.title.trim().is_empty()
    {
        let label = escape_html(&take_chars(work.title.trim(), 80));
        let date = work.date.trim();
        if !date.is_empty() && date != "未知" {
            works.push(t("detail_latest_title_date", &[&label, &escape_html(date)]));
        } else {
            works.push(t("detail_latest_title", &[&label]));
        }
    }

    let mut alias_lines: Vec<String> = Vec::new();
    if !cleaned_aliases.is_empty() {
        let joined = cleaned_aliases
            .iter()
            .map(|alias| escape_html(alias))
            .collect::<Vec<_>>()
            .join(" / ");
        alias_lines.push(t("detail_aliases", &[&joined]));
    }

    let sections: [(&str, &Vec<String>); 7] = [
        ("ui_section_bio", &bio),
        ("ui_section_basic", &basic),
        ("ui_section_body", &body),
        ("ui_section_career", &career),
        ("ui_section_works", &works),
        ("ui_section_extra", &extra_details),
        ("ui_section_aliases", &alias_lines),
    ];
    let mut blocks: Vec<String> = Vec::new();
    for (section_key, section_lines) in sections {
        if !section_lines.is_empty() {
            let rendered = if section_key == "ui_section_bio" {
                section_lines
                    .iter()
                    .map(|line| format!("<blockquote>{line}</blockquote>"))
                    .collect::<Vec<_>>()
            } else {
                section_lines.clone()
            };
            blocks.push(section(&t(section_key, &[]), &rendered));
        }
    }
    if blocks.is_empty() {
        return None;
    }

    Some(join_blocks(&blocks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MergedWork, WikiExtra};

    fn tf(
        translations: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str, &[&str]) -> String {
        move |key, args| {
            let template = translations
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| *v)
                .unwrap_or(key);
            let mut out = template.to_string();
            for arg in args {
                if let Some(pos) = out.find("{}") {
                    out.replace_range(pos..pos + 2, arg);
                }
            }
            out
        }
    }

    #[test]
    fn age_and_career_helpers() {
        assert_eq!(
            compute_age("1993-08-19", NaiveDate::from_ymd_opt(2026, 8, 20).unwrap()),
            Some(33)
        );
        assert_eq!(
            compute_age("1993-08-19", NaiveDate::from_ymd_opt(2026, 8, 18).unwrap()),
            Some(32)
        );
        assert_eq!(
            compute_age("1993", NaiveDate::from_ymd_opt(2026, 8, 18).unwrap()),
            None
        );
        assert_eq!(
            compute_age("", NaiveDate::from_ymd_opt(2026, 8, 18).unwrap()),
            None
        );
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert_eq!(career_status("2010年—2020年", today), Some("retired"));
        assert_eq!(career_status("2015年—", today), None);
        assert_eq!(career_status("2015年—2026年", today), None);
        assert_eq!(career_status("", today), None);
        assert_eq!(debut_from_active_years("2015年—"), "2015年");
        assert_eq!(debut_from_active_years(""), "");
    }

    #[test]
    fn format_all_fields() {
        static TRANSLATIONS: &[(&str, &str)] = &[
            ("detail_age", "<b>年龄</b>  {} 岁 · {}"),
            ("detail_birthplace", "<b>出生地</b>  {}"),
            ("detail_blood_type", "<b>血型</b>  {}"),
            ("detail_debut", "<b>出道</b>  {}"),
            ("detail_status", "<b>状态</b>  {}"),
            ("detail_status_retired", "已引退"),
            ("detail_aliases", "<b>其他名字</b>  {}"),
            ("detail_work_stats", "<b>作品</b>  共 {} 部 · 最新 {}"),
            ("detail_work_count_only", "<b>作品</b>  共 {} 部"),
            ("detail_work_latest_only", "<b>作品</b>  最新 {}"),
            ("ui_section_bio", "简介"),
            ("ui_section_basic", "基本资料"),
            ("ui_section_body", "身材"),
            ("ui_section_career", "职业"),
            ("ui_section_works", "作品"),
            ("ui_section_extra", "更多"),
            ("ui_section_aliases", "别名"),
        ];
        let t = tf(TRANSLATIONS);
        let profile = ActressProfile {
            found: true,
            query: "三上悠亜".to_string(),
            star_name: Some("三上悠亜".to_string()),
            star_id: Some("X".to_string()),
            extra_info: Some(WikiExtra {
                birth_date: "1993-08-19".to_string(),
                birthplace: "东京都".to_string(),
                blood_type: "A型".to_string(),
                debut: "2015年".to_string(),
                active_years: "2010年—2020年".to_string(),
                ..Default::default()
            }),
            aliases: vec!["Yua Mikami".to_string(), "三上悠亜".to_string()],
            work_count: Some(126),
            latest_works: Some(vec![MergedWork {
                id: "W1".to_string(),
                date: "2024-06-15".to_string(),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let text =
            format_profile_detail(&profile, &t, NaiveDate::from_ymd_opt(2026, 8, 20).unwrap())
                .expect("detail text");
        assert!(text.starts_with("<b>基本资料</b>\n<b>年龄</b>  33 岁 · 1993-08-19"));
        assert!(!text.contains("详细资料"));
        assert!(text.contains("<b>出生地</b>  东京都"));
        assert!(text.contains("<b>血型</b>  A型"));
        assert!(text.contains("<b>出道</b>  2015年"));
        assert!(text.contains("<b>状态</b>  已引退"));
        assert!(text.contains("<b>其他名字</b>  Yua Mikami / 三上悠亜"));
        assert!(text.contains("<b>作品</b>  共 126 部 · 最新 2024-06-15"));
    }

    #[test]
    fn latest_only_and_count_only() {
        let t = |key: &str, args: &[&str]| {
            let value = match key {
                "detail_work_latest_only" => "<b>作品</b>  最新 {}",
                "detail_work_count_only" => "<b>作品</b>  共 {} 部",
                other => other,
            };
            let mut out = value.to_string();
            for arg in args {
                if let Some(pos) = out.find("{}") {
                    out.replace_range(pos..pos + 2, arg);
                }
            }
            out
        };
        let only_date = ActressProfile {
            found: true,
            latest_works: Some(vec![MergedWork {
                id: "W1".to_string(),
                date: "2024-06-15".to_string(),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let text =
            format_profile_detail(&only_date, &t, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert!(text.unwrap().contains("<b>作品</b>  最新 2024-06-15"));
        let count_only = ActressProfile {
            found: true,
            work_count: Some(126),
            ..Default::default()
        };
        let text = format_profile_detail(
            &count_only,
            &t,
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
        );
        assert!(text.unwrap().contains("<b>作品</b>  共 126 部"));
        let empty = ActressProfile {
            found: true,
            ..Default::default()
        };
        assert!(
            format_profile_detail(&empty, &t, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
                .is_none()
        );
        let not_found = ActressProfile::not_found("x", None);
        assert!(
            format_profile_detail(&not_found, &t, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
                .is_none()
        );
    }

    #[test]
    fn escapes_html_and_falls_back_for_debut() {
        let t = |key: &str, args: &[&str]| {
            let template = match key {
                "detail_birthplace" => "<b>出生地</b>  {}",
                "detail_debut" => "<b>出道</b>  {}",
                "detail_active_years" => "<b>活跃</b>  {}",
                other => other,
            };
            let mut out = template.to_string();
            for arg in args {
                if let Some(pos) = out.find("{}") {
                    out.replace_range(pos..pos + 2, arg);
                }
            }
            out
        };
        let profile = ActressProfile {
            found: true,
            extra_info: Some(WikiExtra {
                birthplace: "<b>东京</b>".to_string(),
                active_years: "2015年—".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let text =
            format_profile_detail(&profile, &t, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
                .unwrap();
        assert!(text.contains("&lt;b&gt;东京&lt;/b&gt;"));
        assert!(text.contains("<b>出道</b>  2015年"));
    }
}
