use javbot_core::config::BotConfig;
use javbot_core::services::ActressService;
use javbot_core::telegram::{MediaGroupItem, PhotoInput, TelegramClient};
use std::time::Duration;

#[tokio::main]
async fn main() {
    let config = BotConfig::from_env().expect("config");
    let chat_id = std::env::var("PROBE_CHAT_ID")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .or(config.admin_user_id);

    if std::env::var("PROBE_TELEGRAM").ok().as_deref() == Some("1") {
        let Some(chat_id) = chat_id else {
            println!("telegram: no PROBE_CHAT_ID / ADMIN_USER_ID, skipped");
            return;
        };
        let client =
            TelegramClient::new(&config.token, &config.proxy_addr).expect("telegram client");
        match client
            .send_message(
                chat_id,
                "<b>JavBot-Rust</b> live probe: sendMessage ok",
                Some("HTML"),
                None,
                true,
            )
            .await
        {
            Ok(msg) => println!("telegram.send_message: ok id={}", msg.message_id),
            Err(err) => println!("telegram.send_message: ERR {err}"),
        }
        let photo = std::env::var("PROBE_IMAGE_FILE")
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .map(PhotoInput::Bytes)
            .unwrap_or_else(|| {
                PhotoInput::Url("https://picsum.photos/seed/javbot-rust/300/200".to_string())
            });
        match client
            .send_photo(
                chat_id,
                photo,
                "JavBot-Rust live probe: sendPhoto",
                Some("HTML"),
                None,
            )
            .await
        {
            Ok(msg) => println!("telegram.send_photo: ok id={}", msg.message_id),
            Err(err) => println!("telegram.send_photo: ERR {err}"),
        }
        let items = vec![
            MediaGroupItem {
                photo: PhotoInput::Url("https://picsum.photos/seed/javbot-a/300/200".to_string()),
                caption: Some("JavBot-Rust live probe: media group A".to_string()),
                parse_mode: Some("HTML".to_string()),
            },
            MediaGroupItem {
                photo: PhotoInput::Url("https://picsum.photos/seed/javbot-b/300/200".to_string()),
                caption: Some("JavBot-Rust live probe: media group B".to_string()),
                parse_mode: Some("HTML".to_string()),
            },
        ];
        match client.send_media_group(chat_id, &items).await {
            Ok(msgs) => println!("telegram.send_media_group: ok count={}", msgs.len()),
            Err(err) => println!("telegram.send_media_group: ERR {err}"),
        }
    }

    let service = match ActressService::new(&config) {
        Ok(service) => service,
        Err(err) => {
            println!("service init: ERR {err}");
            return;
        }
    };

    let profile = match tokio::time::timeout(
        Duration::from_secs(120),
        service.query_profile_async(
            &std::env::var("PROBE_QUERY").unwrap_or_else(|_| "三上悠亚".to_string()),
        ),
    )
    .await
    {
        Ok(profile) => profile,
        Err(_) => {
            println!("profile: TIMEOUT");
            service.flush_caches();
            return;
        }
    };
    println!(
        "profile: found={} star={:?} matched={:?} work_count={:?} latest={} wiki={:?} aliases={} extra={}",
        profile.found,
        profile.star_name,
        profile.matched_name,
        profile.work_count,
        profile.latest_works.as_ref().map(|w| w.len()).unwrap_or(0),
        profile.wiki_url,
        profile.aliases.len(),
        profile.extra_info.is_some()
    );
    if let Some(works) = profile.latest_works.as_ref() {
        for work in works.iter().take(3) {
            println!(
                "  work: id={:?} date={:?} title={:?} img={} magnets={}",
                work.id,
                work.date,
                work.title,
                !work.img.is_empty(),
                work.magnets.len()
            );
        }
    }
    let code = std::env::var("PROBE_MAGNET_CODE")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            profile
                .latest_works
                .as_deref()
                .and_then(|works| works.first())
                .map(|work| work.id.clone())
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| "SSIS-123".to_string())
        });
    match tokio::time::timeout(
        Duration::from_secs(90),
        service.get_av_magnets_async(&code, 5),
    )
    .await
    {
        Ok(lookup) => {
            println!(
                "magnets({code}): links={} sources={:?} failed={:?} cached={} stale={}",
                lookup.links.len(),
                lookup.sources,
                lookup.failed,
                lookup.cached,
                lookup.stale
            );
            for link in lookup.links.iter().take(3) {
                println!(
                    "  magnet: source={} size={} seeders={} title={:?}",
                    link.source, link.size, link.seeders, link.title
                );
            }
        }
        Err(_) => println!("magnets({code}): TIMEOUT"),
    }
    match tokio::time::timeout(Duration::from_secs(90), service.get_hot_star_rankings(5, 1)).await {
        Ok(stars) => println!(
            "rank page1: count={} names={:?}",
            stars.len(),
            stars
                .iter()
                .take(5)
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        ),
        Err(_) => println!("rank: TIMEOUT"),
    }
    match tokio::time::timeout(
        Duration::from_secs(90),
        service.get_recent_debut_actresses(),
    )
    .await
    {
        Ok(stars) => println!(
            "rookie: count={} names={:?}",
            stars.len(),
            stars
                .iter()
                .take(3)
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        ),
        Err(_) => println!("rookie: TIMEOUT"),
    }
    service.flush_caches();
    service.stop_rank_background_refresh();
}
