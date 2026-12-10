use crate::types::*;
use chrono::{DateTime, NaiveDate};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Meta {
    name: String,
    skin: String,
    champion: String,
    base: u64,
    free_base: bool,
    colors: Vec<String>,
    image: String,
}
pub fn metadata(skins: &Value, champions: &Value) -> HashMap<u64, Meta> {
    let names: HashMap<_, _> = rows(champions)
        .iter()
        .filter_map(|c| Some((c["id"].as_u64()?, text(&c["name"]))))
        .collect();
    let mut map = HashMap::new();
    let skins: Vec<_> = match skins {
        Value::Object(o) => o.values().collect(),
        _ => rows(skins).iter().collect(),
    };
    for s in skins {
        let Some(base) = s["id"].as_u64() else {
            continue;
        };
        for c in rows(&s["chromas"]) {
            let Some(id) = c["id"].as_u64() else { continue };
            let image = [&c["chromaPath"], &c["tilePath"], &s["tilePath"]]
                .into_iter()
                .filter_map(Value::as_str)
                .find(|p| !p.is_empty())
                .unwrap_or_default();
            map.insert(
                id,
                Meta {
                    name: text(&c["name"]).into(),
                    skin: text(&s["name"]).into(),
                    champion: names
                        .get(&(base / 1000))
                        .copied()
                        .unwrap_or_default()
                        .into(),
                    base,
                    free_base: s["isBase"] == true,
                    image: image.into(),
                    colors: rows(&c["colors"])
                        .iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect(),
                },
            );
        }
    }
    map
}
fn timestamp(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp_millis())
        .ok()
        .or_else(|| {
            Some(
                NaiveDate::parse_from_str(s, "%Y-%m-%d")
                    .ok()?
                    .and_hms_opt(0, 0, 0)?
                    .and_utc()
                    .timestamp_millis(),
            )
        })
}
fn active(start: &Value, end: &Value, now: i64) -> bool {
    let start = text(start);
    let end = text(end);
    (start.is_empty() || timestamp(start).is_some_and(|v| v <= now))
        && (end.is_empty() || timestamp(end).is_some_and(|v| v > now))
}
pub fn owned_ids(data: Option<&Value>) -> Option<HashSet<u64>> {
    Some(
        data?
            .as_array()?
            .iter()
            .filter(|r| {
                r["owned"] != false
                    && r["quantity"].as_u64() != Some(0)
                    && r["rental"] != true
                    && r["f2p"] != true
            })
            .filter_map(|r| r["itemId"].as_u64())
            .collect(),
    )
}
pub fn catalog(
    data: &Value,
    meta: &HashMap<u64, Meta>,
    skins: Option<&HashSet<u64>>,
    chromas: Option<&HashSet<u64>>,
    now: i64,
) -> Result<Vec<Item>> {
    let source = data
        .as_array()
        .ok_or_else(|| Error::new(503, "客户端商店目录格式异常。"))?;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for r in source {
        let ty = text(&r["inventoryType"]);
        let sub = text(&r["subInventoryType"]);
        let Some(id) = r["itemId"].as_u64() else {
            continue;
        };
        let m = meta.get(&id);
        if ty != "CHROMA"
            && !(ty == "CHAMPION_SKIN"
                && (m.is_some()
                    || sub.eq_ignore_ascii_case("chroma")
                    || sub.eq_ignore_ascii_case("recolor")))
        {
            continue;
        }
        if r["active"] == false || !active(&r["releaseDate"], &r["inactiveDate"], now) {
            continue;
        }
        let sale = &r["sale"];
        let sale_prices = if active(&sale["startDate"], &sale["endDate"], now) {
            rows(&sale["prices"])
        } else {
            &[]
        };
        let Some(p) = sale_prices
            .iter()
            .chain(
                rows(&r["prices"])
                    .iter()
                    .filter(|p| !sale_prices.iter().any(|s| s["currency"] == p["currency"])),
            )
            .find(|p| be(&p["currency"]) && p["cost"].is_u64())
        else {
            continue;
        };
        let loc = &r["localizations"];
        let name = loc["zh_CN"]["name"]
            .as_str()
            .or(loc["zh_cn"]["name"].as_str())
            .or(m.map(|x| x.name.as_str()))
            .or_else(|| loc.as_object()?.values().next()?["name"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("炫彩 {id}"));
        let key = format!("{ty}-{id}");
        if !seen.insert(key.clone()) {
            continue;
        }
        let asset = m
            .map(|x| x.image.as_str())
            .filter(|p| !p.is_empty())
            .unwrap_or(text(&r["iconUrl"]))
            .to_owned();
        let needs_skin = skins.is_some_and(|owned| {
            m.is_some_and(|s| !s.free_base && !owned.contains(&s.base))
                || rows(&r["itemRequirements"]).iter().any(|v| {
                    v["inventoryType"] == "CHAMPION_SKIN"
                        && v["itemId"].as_u64().is_some_and(|id| !owned.contains(&id))
                })
        });
        items.push(Item {
            image: if asset.is_empty() {
                String::new()
            } else {
                format!("/art/{key}")
            },
            key,
            item_id: id,
            inventory_type: ty.into(),
            sub_inventory_type: sub.into(),
            name,
            champion: m.map(|m| m.champion.clone()).unwrap_or_default(),
            skin: m.map(|m| m.skin.clone()).unwrap_or_default(),
            colors: m.map(|m| m.colors.clone()).unwrap_or_default(),
            asset,
            price: p["cost"].as_u64().unwrap(),
            currency: text(&p["currency"]).into(),
            owned: skins.is_some_and(|s| s.contains(&id))
                || chromas.is_some_and(|s| s.contains(&id)),
            needs_skin,
            pending: false,
        });
    }
    Ok(items)
}
