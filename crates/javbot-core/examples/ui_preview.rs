use javbot_core::callback::CallbackStore;
use javbot_core::formatters::favorites::FavCardInfo;
use javbot_core::formatters::push::{DigestItem, format_digest};
use javbot_core::formatters::report::{
    ReportData, ReportGroup, ReportLatest, ReportWork, format_report,
};
use javbot_core::formatters::{
    format_magnet_summary, format_profile, format_push_notification, format_rankings,
    render_favorite_card,
};
use javbot_core::models::{
    ActorSearchResult, ActressProfile, FavoriteEntry, MagnetLink, MergedWork, SocialLink, WikiExtra,
};
use javbot_core::services::i18n::I18nService;
use std::collections::HashMap;

fn main() {
    let i18n = I18nService::new("zh_CN");
    let store = CallbackStore::new(
        604800,
        std::env::temp_dir().join("javbot-ui-preview-callbacks.json"),
    )
    .unwrap();
    for lang in ["zh_CN", "en_US", "ja_JP"] {
        let t = |key: &str, args: &[&str]| i18n.tf(key, lang, args);
        println!("\n================ {lang} PROFILE ================");
        let profile = ActressProfile {
            found: true,
            query: "三上悠亜".into(),
            star_name: Some("三上悠亜".into()),
            star_id: Some("SSIS-123".into()),
            wiki_url: Some("https://ja.wikipedia.org/wiki/三上悠亜".into()),
            wiki_title: Some("三上悠亜".into()),
            catalog_url: Some("https://javdb.com/actors/abc".into()),
            extra_info: Some(WikiExtra {
                bio: "2015年にデビューした女優。映画や舞台でも活動し、幅広い層に支持されている。"
                    .into(),
                birth_date: "1993-08-19".into(),
                height: "159".into(),
                measurements: "85 - 58 - 88".into(),
                cup: "G".into(),
                birthplace: "愛知県".into(),
                blood_type: "A".into(),
                occupation: "女優".into(),
                agency: "エイトマン".into(),
                debut: "2015年".into(),
                active_years: "2015年—".into(),
                aliases: vec!["Yua Mikami".into()],
                socials: vec![SocialLink {
                    label: "X".into(),
                    url: "https://x.com/yua_mikami".into(),
                }],
                ..Default::default()
            }),
            aliases: vec!["Yua Mikami".into()],
            work_count: Some(126),
            latest_works: Some(vec![MergedWork {
                id: "SSIS-999".into(),
                title: "最新作のタイトル".into(),
                date: "2026-12-01".into(),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let (text, kb) = format_profile(
            &profile,
            Some(1),
            false,
            chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
            Some("nav:page:favlist:page:1:sort:date"),
            &store,
            &t,
        );
        println!(
            "{text}\n-- buttons: {:?}",
            kb.map(|k| k.inline_keyboard.len())
        );

        let work = MergedWork {
            id: "SSIS-123".into(),
            title: "New Release Title".into(),
            date: "2026-12-20".into(),
            url: "https://example.com/work".into(),
            magnets: vec![MagnetLink {
                magnet: "magnet:?xt=urn:btih:ABCDEF123456".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        println!("\n================ {lang} PUSH ================");
        let (push_text, push_kb) = format_push_notification("三上悠亜", &work, &store, &t);
        println!("{push_text}\n-- buttons: {:?}", push_kb.inline_keyboard);

        println!("\n================ {lang} DIGEST ================");
        let digest_items = vec![
            DigestItem {
                source_type: "favorite".into(),
                source_name: "三上悠亜".into(),
                work: MergedWork {
                    id: "SSIS-999".into(),
                    title: "New Release Title".into(),
                    date: "2026-12-20".into(),
                    ..Default::default()
                },
            },
            DigestItem {
                source_type: "favorite".into(),
                source_name: "三上悠亜".into(),
                work: MergedWork {
                    id: "SSIS-998".into(),
                    title: "Another Release".into(),
                    date: "2026-12-18".into(),
                    ..Default::default()
                },
            },
            DigestItem {
                source_type: "favorite".into(),
                source_name: "河北彩花".into(),
                work: MergedWork {
                    id: "SSIS-888".into(),
                    title: "Second Release".into(),
                    date: "2026-12-19".into(),
                    ..Default::default()
                },
            },
            DigestItem {
                source_type: "series".into(),
                source_name: "【初撮り】ネットでAV応募→AV体験撮影".into(),
                work: MergedWork {
                    id: "SIRO-5795".into(),
                    title: "Debut Story".into(),
                    date: "2026-12-20".into(),
                    ..Default::default()
                },
            },
            DigestItem {
                source_type: "series".into(),
                source_name: "【初撮り】ネットでAV応募→AV体験撮影".into(),
                work: MergedWork {
                    id: "SIRO-5794".into(),
                    title: "Another Story".into(),
                    date: "2026-12-18".into(),
                    ..Default::default()
                },
            },
        ];
        let (digest_text, digest_kb) = format_digest(&digest_items, "2026-12-22", &store, &t);
        println!(
            "{digest_text}\n-- buttons: {:?}",
            digest_kb
                .inline_keyboard
                .iter()
                .map(|row| row.iter().map(|b| b.text.clone()).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );

        println!("\n================ {lang} REPORT ================");
        let report = ReportData {
            total_favorites: 8,
            checked_favorites: 8,
            range_start: "12-19".into(),
            range_end: "12-22".into(),
            recent_total: 3,
            recent_actresses: 2,
            groups: vec![
                ReportGroup {
                    actress_name: "三上悠亜".into(),
                    works: vec![
                        ReportWork {
                            av_id: "SSIS-999".into(),
                            title: "New Release Title".into(),
                            date: "2026-12-20".into(),
                            magnet_count: 3,
                        },
                        ReportWork {
                            av_id: "SSIS-997".into(),
                            title: "Another Release".into(),
                            date: "2026-12-19".into(),
                            magnet_count: 0,
                        },
                    ],
                },
                ReportGroup {
                    actress_name: "河北彩花".into(),
                    works: vec![ReportWork {
                        av_id: "SSIS-888".into(),
                        title: "Second Release".into(),
                        date: "2026-12-21".into(),
                        magnet_count: 2,
                    }],
                },
            ],
            omitted_recent: 0,
            quiet_names: vec![
                "本郷愛".into(),
                "七沢みあ".into(),
                "東雲みれい".into(),
                "白桃花".into(),
                "石原希望".into(),
                "深田えいみ".into(),
            ],
            unavailable: 0,
            latest_release: None,
        };
        let (report_text, report_kb) = format_report(&report, &store, &t);
        println!(
            "{report_text}\n-- buttons: {:?}",
            report_kb
                .inline_keyboard
                .iter()
                .map(|row| row.iter().map(|b| b.text.clone()).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );

        println!("\n================ {lang} REPORT QUIET ================\n");
        let report_quiet = ReportData {
            total_favorites: 8,
            checked_favorites: 8,
            range_start: "12-19".into(),
            range_end: "12-22".into(),
            recent_total: 0,
            recent_actresses: 0,
            groups: Vec::new(),
            omitted_recent: 0,
            quiet_names: vec![
                "本郷愛".into(),
                "七沢みあ".into(),
                "東雲みれい".into(),
                "白桃花".into(),
                "石原希望".into(),
                "深田えいみ".into(),
                "河北彩花".into(),
            ],
            unavailable: 0,
            latest_release: Some(ReportLatest {
                actress_name: "三上悠亜".into(),
                work: ReportWork {
                    av_id: "SSIS-990".into(),
                    title: "Earlier Release".into(),
                    date: "2026-12-12".into(),
                    magnet_count: 2,
                },
            }),
        };
        let (quiet_text, _) = format_report(&report_quiet, &store, &t);
        println!("{quiet_text}");

        println!("\n================ {lang} MAGNETS ================\n");
        let items = vec![
            MagnetLink {
                title: "SSIS-123 1080p 中字".into(),
                magnet: "magnet:?xt=urn:btih:AAAA".into(),
                size: "2.1 GB".into(),
                source: "sukebei".into(),
                tags: vec!["中字".into()],
                seeders: 42,
            },
            MagnetLink {
                title: "SSIS-123 720p".into(),
                magnet: "magnet:?xt=urn:btih:BBBB".into(),
                size: "1.2 GB".into(),
                source: "javbus".into(),
                tags: vec![],
                seeders: 7,
            },
        ];
        let detail = vec![
            format!("<b>{}</b>", t("magnet_detail_title", &[])),
            format!(
                "<b>{}</b>  <code>SSIS-123</code>",
                t("magnet_av_id_label", &[])
            ),
            format!("<b>{}</b>  New Release Title", t("magnet_title_label", &[])),
        ];
        let (magnet_text, _) =
            format_magnet_summary("SSIS-123", &items, &detail, "", "magnet_no_result", &t);
        println!("{magnet_text}");

        println!("\n================ {lang} FAVORITE ================\n");
        let fav = FavoriteEntry {
            actress_name: "三上悠亜".into(),
            created_at: Some("2026-11-02 10:00:00".into()),
            ..Default::default()
        };
        let info = FavCardInfo {
            birth_date: "1993-08-19".into(),
            height: "159 厘米".into(),
            cup: "G".into(),
            measurements: "85 - 58 - 88 cm".into(),
            birthplace: "愛知県".into(),
            blood_type: "A".into(),
            debut: "2015".into(),
            active_years: "2015—".into(),
            aliases: vec!["Yua Mikami".into()],
            work_count: Some(126),
            latest_work_id: "SSIS-999".into(),
            latest_work_date: "2026-12-20".into(),
            socials: vec![SocialLink {
                label: "X".into(),
                url: "https://x.com/yua_mikami".into(),
            }],
            ..Default::default()
        };
        let (fav_text, fav_kb) = render_favorite_card(
            &fav,
            1,
            12,
            Some(&info),
            "date",
            &HashMap::new(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
            &store,
            &t,
        );
        println!(
            "{fav_text}\n-- buttons: {:?}",
            fav_kb
                .inline_keyboard
                .iter()
                .map(|r| r.iter().map(|b| b.text.clone()).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );

        println!("\n================ {lang} RANKING ================\n");
        let stars = vec![
            ActorSearchResult {
                name: "三上悠亜".into(),
                ..Default::default()
            },
            ActorSearchResult {
                name: "河北彩花".into(),
                ..Default::default()
            },
        ];
        let rank_text = format_rankings(&stars, 1, 20, &t, "rank");
        println!("{rank_text}");
    }
}
