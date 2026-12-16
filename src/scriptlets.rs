//! Скриптлеты в стиле uBlock Origin (`example.com##+js(json-prune, ...)`).
//!
//! Исходники лежат в `assets/scriptlets.js` и встраиваются в .exe. Каждый блок
//! превращается в `adblock::resources::Resource`, после чего движок Brave сам
//! подбирает нужные скриптлеты для страницы и подставляет аргументы.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::{Engine as _, engine::general_purpose::STANDARD};

const SOURCE: &str = include_str!("../assets/scriptlets.js");

/// Бит доверия: скриптлеты `trusted-*` работают только из доверенных списков (uBlock filters).
pub const TRUSTED: PermissionMask = PermissionMask::from_bits(0b0000_0001);

pub fn resources() -> Vec<Resource> {
    let mut out = Vec::new();
    let mut current: Option<(Resource, String)> = None;

    let flush = |cur: &mut Option<(Resource, String)>, out: &mut Vec<Resource>| {
        if let Some((mut res, body)) = cur.take() {
            res.content = STANDARD.encode(body.trim());
            out.push(res);
        }
    };

    for line in SOURCE.lines() {
        if let Some(name) = line.strip_prefix("//# name:") {
            flush(&mut current, &mut out);
            current = Some((
                Resource {
                    name: name.trim().to_string(),
                    aliases: vec![],
                    kind: ResourceType::Mime(MimeType::ApplicationJavascript),
                    content: String::new(),
                    dependencies: vec![],
                    permission: PermissionMask::default(),
                },
                String::new(),
            ));
            continue;
        }
        let Some((res, body)) = current.as_mut() else { continue };
        if let Some(v) = line.strip_prefix("//# aliases:") {
            res.aliases = split_list(v);
        } else if let Some(v) = line.strip_prefix("//# deps:") {
            res.dependencies = split_list(v);
        } else if line.trim() == "//# kind: fn" {
            res.kind = ResourceType::Mime(MimeType::FnJavascript);
        } else if line.trim() == "//# trusted" {
            res.permission = TRUSTED;
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    flush(&mut current, &mut out);
    out
}

fn split_list(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use adblock::{
        Engine,
        lists::{FilterSet, ParseOptions},
    };

    #[test]
    fn scriptlets_are_injected() {
        let res = resources();
        assert!(res.len() > 20, "мало скриптлетов: {}", res.len());

        let mut set = FilterSet::new(false);
        set.add_filter_list(
            "example.com##+js(set, ads.enabled, false)\n\
             example.com##+js(json-prune, playerAds adPlacements)\n\
             example.com##+js(trusted-replace-fetch-response, /ads/, x)\n"
                .to_string(),
            ParseOptions::default(),
        );
        let mut engine = Engine::new_with_filter_set(set);
        engine.use_resources(res);
        let script = engine.url_cosmetic_resources("https://example.com/").injected_script;
        assert!(script.contains("rbSetConstant(\"ads.enabled\", \"false\")"), "{script}");
        assert!(script.contains("rbJsonPrune("));
        assert!(script.contains("function rbPruneObject"), "зависимости не подключены");
        // trusted-скриптлет из недоверенного списка не должен подключаться
        assert!(!script.contains("rbTrustedReplaceFetchResponse("));
    }
}
