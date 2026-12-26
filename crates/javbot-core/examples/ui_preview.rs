use javbot_core::callback::CallbackStore;
use javbot_core::formatters::favorites::{
    FavCardInfo, filter_favorites_local, format_fav_search_prompt, format_fav_search_results,
    format_favorites_index,
};
use javbot_core::formatters::push::{DigestItem, format_digest};
use javbot_core::formatters::report::{
    ReportData, ReportGroup, ReportLatest, ReportWork, format_report,
};
use javbot_core::formatters::{
    format_magnet_summary, format_profile, format_push_notification, format_rankings,
    render_favorite_card,
};
use javbot_core::handlers::common::{
    collection_view, discover_view, help_text, magnet_prompt, menu_text, search_prompt,
    settings_view, startup_message_text,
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

        println!("\n================ {lang} FAVORITES INDEX ================\n");
        // Synthetic catalogue: 23 favorites, page 2 shows global numbers 11..20.
        let index_entries: Vec<FavoriteEntry> = (0..23)
            .map(|idx| FavoriteEntry {
                actress_name: format!("三上悠亜 {:02}", idx + 1),
                created_at: Some(format!("2026-01-{:02} 10:00:00", (idx % 28) + 1)),
                ..Default::default()
            })
            .collect();
        let (fav_index_text, _, fav_index_kb) =
            format_favorites_index(&index_entries, 2, "date", &t);
        println!("{fav_index_text}");
        println!(
            "-- buttons: {:?}",
            fav_index_kb
                .inline_keyboard
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|b| {
                            (
                                b.text.clone(),
                                b.callback_data.clone().unwrap_or_default(),
                                b.style.clone(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        );

        println!("\n================ {lang} FAVORITES SEARCH PROMPT ================\n");
        let (prompt_text, prompt_kb) = format_fav_search_prompt(128, &t);
        println!("{prompt_text}");
        println!("-- buttons: {:?}", prompt_kb.inline_keyboard);

        println!("\n================ {lang} FAVORITES SEARCH ================\n");
        // Synthetic results: matches by name/alias among the catalogue entries.
        let search_entries: Vec<FavoriteEntry> = vec![
            FavoriteEntry {
                actress_name: "三上悠亜".into(),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "河北彩花".into(),
                actress_data: Some(serde_json::json!({
                    "extra_info": {"aliases": ["Saika Kawakita"], "nickname": "Kawa-chan"}
                })),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "明日花キララ".into(),
                ..Default::default()
            },
            FavoriteEntry {
                actress_name: "三上彩".into(),
                ..Default::default()
            },
        ];
        let matches = filter_favorites_local(&search_entries, "彩");
        // Simulated signed-callback builder (no CallbackStore dependency here).
        let signed = |prefix: &str, payload: &str| {
            format!("act:{prefix}:<8hexkey>:<16hexsig>:1766800000 [{payload}]")
        };
        let (fav_search_text, _, fav_search_kb) =
            format_fav_search_results("彩", &matches, 1, "date", &signed, &t);
        println!("{fav_search_text}");
        println!(
            "-- buttons: {:?}",
            fav_search_kb
                .inline_keyboard
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|b| (b.text.clone(), b.callback_data.clone().unwrap_or_default()))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        );

        println!("\n================ {lang} FAVORITES SEARCH EMPTY ================\n");
        let (empty_text, _, empty_kb) =
            format_fav_search_results("zzz", &[], 1, "date", &signed, &t);
        println!("{empty_text}");
        println!(
            "-- buttons: {:?}",
            empty_kb
                .inline_keyboard
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|b| (b.text.clone(), b.callback_data.clone().unwrap_or_default()))
                        .collect::<Vec<_>>()
                })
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

        println!("\n================ {lang} STARTUP MESSAGE ================\n");
        println!("{}", startup_message_text(&i18n, "1.1.0", lang));
    }

    let dir = std::env::temp_dir().join(format!("javbot-ui-preview-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // Subprocess-free: build an AppState from a minimal in-memory config.
    let cfg = build_preview_config(dir.join("ui-preview.db"));
    for lang in ["zh_CN", "en_US", "ja_JP"] {
        rt.block_on(async {
            let state = javbot_core::app::AppState::build(cfg.clone())
                .await
                .expect("preview state");
            state.favorites.sync_user(1, None, None, None).await;
            state.favorites.set_user_language(1, lang).await;
            println!("\n================ {lang} MENU ================\n");
            println!("{}", menu_text(&state, lang));
            for (name, (text, kb)) in [
                ("DISCOVER", discover_view(&state, lang)),
                ("COLLECTION", collection_view(&state, lang)),
                ("SEARCH PROMPT", search_prompt(&state, lang)),
                ("MAGNET PROMPT", magnet_prompt(&state, lang)),
            ] {
                println!("\n================ {lang} {name} ================\n");
                println!("{text}");
                println!(
                    "-- buttons: {:?}",
                    kb.inline_keyboard
                        .iter()
                        .map(|r| r.iter().map(|b| b.text.clone()).collect::<Vec<_>>())
                        .collect::<Vec<_>>()
                );
            }
            println!("\n================ {lang} HELP ================\n");
            println!("{}", help_text(&state, lang));
            println!("\n================ {lang} SETTINGS ================\n");
            let (text, kb) = settings_view(&state, 1, lang).await;
            println!("{text}");
            println!(
                "-- buttons: {:?}",
                kb.inline_keyboard
                    .iter()
                    .map(|r| r.iter().map(|b| b.text.clone()).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            );
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn build_preview_config(sqlite_path: std::path::PathBuf) -> javbot_core::config::BotConfig {
    javbot_core::config::BotConfig {
        token: "preview-token".to_string(),
        proxy_addr: String::new(),
        sqlite_path: sqlite_path.to_string_lossy().into_owned(),
        latest_limit: 5,
        top_limit: 5,
        send_latest_covers: true,
        latest_cover_limit: 3,
        magnet_limit: 5,
        magnet_timeout: 20,
        magnet_cache_ttl: 300,
        magnet_source_timeout: 8,
        magnet_total_timeout: 18,
        magnet_stale_ttl: 86400,
        profile_cache_ttl: 1800,
        uncensored: false,
        allowed_user_ids: Default::default(),
        push_check_interval: 3600,
        push_enabled_global: false,
        push_batch_delay: 5,
        push_digest_enabled: true,
        push_digest_interval: 86400,
        push_magnet_check_interval: 14400,
        push_magnet_watch_ttl: 604800,
        push_quiet_enabled: true,
        push_quiet_start: 23,
        push_quiet_end: 8,
        display_tz: "Asia/Tokyo".to_string(),
        admin_user_id: None,
        log_level: "INFO".to_string(),
        i18n_default_language: "zh_CN".to_string(),
        rank_limit_default: 20,
        rank_page_default: 1,
        rank_cache_ttl: 900,
        rank_feature_avatars: false,
        rank_avatar_limit: 3,
    }
}
