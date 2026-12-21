use crate::models::StarInfo;
use crate::services::sources::javbus::JavBusClient;
use crate::util::text::{contains_cjk, normalize_name};
use ferrous_opencc::OpenCC;
use ferrous_opencc::config::BuiltinConfig;
use pinyin::ToPinyin;
use std::collections::{HashMap, HashSet};

/// 姓名匹配与别名查找子服务。
pub struct NameMatchService {
    s2t: Option<OpenCC>,
    t2s: Option<OpenCC>,
    alias_map: HashMap<String, String>,
}

impl NameMatchService {
    pub fn new() -> Self {
        let s2t = OpenCC::from_config(BuiltinConfig::S2t).ok();
        let t2s = OpenCC::from_config(BuiltinConfig::T2s).ok();
        if s2t.is_none() || t2s.is_none() {
            tracing::warn!("OpenCC 初始化失败，简繁转换将按原文返回");
        }
        Self {
            s2t,
            t2s,
            alias_map: Self::default_alias_map(),
        }
    }

    pub fn alias_map(&self) -> &HashMap<String, String> {
        &self.alias_map
    }

    fn to_traditional(&self, text: &str) -> String {
        match &self.s2t {
            Some(conv) => conv.convert(text),
            None => text.to_string(),
        }
    }

    fn to_simplified(&self, text: &str) -> String {
        match &self.t2s {
            Some(conv) => conv.convert(text),
            None => text.to_string(),
        }
    }

    pub fn name_candidates(&self, name: &str) -> Vec<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut candidates: Vec<String> = Vec::new();

        let mut add = |v: &str| {
            let vv = normalize_name(v);
            if !vv.is_empty() && seen.insert(vv.clone()) {
                candidates.push(vv);
            }
        };

        if let Some(alias) = self.alias_map.get(name) {
            add(alias);
        }
        add(name);
        let no_space = name.replace(' ', "");
        add(&no_space);

        if contains_cjk(name) {
            add(&self.to_traditional(name));
            add(&self.to_simplified(name));
            add(&self.to_traditional(&no_space));
            add(&self.to_simplified(&no_space));

            let parts: Vec<String> = name
                .to_pinyin()
                .filter_map(|p| p.map(|p| p.plain().to_string()))
                .collect();
            if !parts.is_empty() {
                add(&parts.join(" "));
                add(&parts.join(""));
                let initials: String = parts
                    .iter()
                    .filter_map(|p| p.chars().next())
                    .map(|c| c.to_lowercase().next().unwrap_or(c))
                    .collect();
                add(&initials);
            }
        }
        candidates
    }

    pub async fn find_star(
        &self,
        javbus: &JavBusClient,
        candidates: &[String],
    ) -> (Option<String>, Option<StarInfo>) {
        for cand in candidates {
            let (code, star) = javbus.check_star_exists(cand).await;
            if code == 200
                && let Some(star) = star
            {
                return (Some(cand.clone()), Some(star));
            }
        }
        for cand in candidates {
            let (code, names) = javbus.fuzzy_search_stars(cand).await;
            if code == 200 && !names.is_empty() {
                for n in names.iter().take(3) {
                    let (code2, star) = javbus.check_star_exists(n).await;
                    if code2 == 200
                        && let Some(star) = star
                    {
                        return (Some(cand.clone()), Some(star));
                    }
                }
            }
        }
        (None, None)
    }

    pub fn default_alias_map() -> HashMap<String, String> {
        [
            ("三上悠亚", "三上悠亜"),
            ("明日花绮罗", "明日花キララ"),
            ("波多野结衣", "はたの ゆい"),
            ("苍井空", "蒼井そら"),
            ("吉泽明步", "吉沢明歩"),
            ("麻生希", "麻生希"),
            ("天海翼", "天海つばさ"),
            ("深田咏美", "深田えいみ"),
            ("桥本有菜", "橋本ありな"),
            ("相泽南", "相沢みなみ"),
            ("桃乃木香奈", "桃乃木かな"),
            ("伊藤舞雪", "伊藤舞雪"),
            ("枫可怜", "楓カレン"),
            ("明里紬", "明里つむぎ"),
            ("高桥圣子", "高橋しょう子"),
            ("天使萌", "天使もえ"),
            ("葵司", "葵つかさ"),
            ("椎名空", "椎名そら"),
            ("凉森玲梦", "涼森れむ"),
            ("河北彩花", "河北彩花"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }
}

impl Default for NameMatchService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_map_contains_expected() {
        let m = NameMatchService::default_alias_map();
        assert_eq!(m.get("三上悠亚").map(String::as_str), Some("三上悠亜"));
        assert_eq!(m.get("苍井空").map(String::as_str), Some("蒼井そら"));
    }

    #[test]
    fn candidates_include_alias_and_pinyin() {
        let svc = NameMatchService::new();
        let cands = svc.name_candidates("三上悠亚");
        assert!(cands.contains(&"三上悠亜".to_string()));
        assert!(cands.iter().any(|c| c.contains("san")));
    }

    #[test]
    fn candidates_normalize_and_dedup() {
        let svc = NameMatchService::new();
        let cands = svc.name_candidates("  TEST  ");
        assert!(cands.contains(&"TEST".to_string()));
    }
}
