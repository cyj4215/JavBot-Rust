pub mod detail;
pub mod favorites;
pub mod magnets;
pub mod profile;
pub mod push;
pub mod rankings;
pub mod report;
pub mod ui;
pub mod works;

pub use detail::{career_status, compute_age, debut_from_active_years, format_profile_detail};
pub use favorites::{FavCardInfo, looks_like_av_id, render_favorite_card, sort_favorites};
pub use magnets::format_magnet_summary;
pub use profile::format_profile;
pub use push::{compact_magnet, format_push_notification};
pub use rankings::{
    RANK_MAX_ENTRIES, RANK_PAGE_SIZE, RANK_SOURCE_PAGE_SIZE, build_rank_keyboard, format_rankings,
    rank_last_page,
};
pub use report::{ReportData, ReportGroup, ReportLatest, ReportWork, format_report};
pub use works::{WorkLike, work_metadata, work_source_url};
