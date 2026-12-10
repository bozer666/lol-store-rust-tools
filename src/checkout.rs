use crate::{
    client::{Network, Session, Store},
    types::*,
};
use serde_json::{json, Value};
use std::collections::HashSet;

const CATEGORIES: [&str; 2] = ["chromas", "emporium_chromas"];
pub fn storefront_owned(net: &Network, s: &Session) -> Result<HashSet<String>> {
    let store = net.store(s)?;
    let mut owned = HashSet::new();
    for category in CATEGORIES {
        let p = store.category(category)?;
        for row in rows(&p["catalog"]).iter().filter(|r| r["owned"] == true) {
            if let (Some(ty), Some(id)) = (row["inventoryType"].as_str(), row["itemId"].as_u64()) {
                owned.insert(format!("{ty}-{id}"));
            }
        }
    }
    Ok(owned)
}
pub enum Payment {
    Widget(Value),
    Storefront(Store, Value),
}

// None 表示报价组件只给出了目录同价的精粹选项，需要再向官方商城独立核价。
pub(crate) fn widget_order(data: &Value, item: &Item) -> Result<Option<Value>> {
    let errors = rows(&data["validationErrors"]);
    if !errors.is_empty() {
        let ids = errors
            .iter()
            .filter_map(|e| e["id"].as_str())
            .collect::<Vec<_>>()
            .join("、");
        return Err(Error::reject(format!("客户端购买校验未通过。{ids}")));
    }
    let choices = if data["item"].is_object() {
        std::slice::from_ref(data)
    } else {
        rows(&data["choices"])
    };
    let mut same_price = false;
    let mut prices = Vec::new();
    for c in choices.iter().filter(|c| item.matches(&c["item"])) {
        if c["item"]["owned"] == true {
            return Err(Error::reject("已经拥有这款炫彩。"));
        }
        if c["item"]["active"] == false {
            return Err(Error::reject("这款炫彩已下架。"));
        }
        for opt in rows(&c["purchaseOptions"]) {
            let [detail] = rows(&opt["priceDetails"]) else {
                continue;
            };
            let key = &detail["itemKey"];
            let price = &detail["price"];
            let Some(cost) = price["price"].as_u64() else {
                continue;
            };
            if !item.matches(key) {
                continue;
            }
            if be(&price["currencyType"]) && cost == item.price {
                if price["purchasable"] == true {
                    return Ok(Some(
                        json!({"items":[{"itemKey":key,"purchaseCurrencyInfo":price,"quantity":1,"source":"cdp"}]}),
                    ));
                }
                same_price = true;
            }
            prices.push(format!(
                "{} {}",
                cost,
                match text(&price["currencyType"]) {
                    "RP" => "点券",
                    "IP" | "BE" | "lol_blue_essence" => "蓝色精粹",
                    s => s,
                }
            ));
        }
    }
    if rows(&data["dependencies"])
        .iter()
        .any(|d| d["owned"] == false)
    {
        return Err(Error::reject("尚未拥有这款炫彩的前置商品。"));
    }
    if same_price {
        return Ok(None);
    }
    if prices.is_empty() {
        return Err(Error::reject("没有可用的单件精粹报价。"));
    }
    Err(Error::reject(format!(
        "目录售价 {} 蓝色精粹，当前单件报价为 {}。",
        item.price,
        prices.join("、")
    )))
}
pub(crate) fn store_line(
    row: &Value,
    item: &Item,
    level: u64,
    balance: Option<u64>,
) -> Result<Value> {
    if !item.matches(row)
        || row["owned"] == true
        || row["active"] == false
        || row["purchaseLimitReached"] == true
        || !rows(&row["requirements"]).is_empty()
        || !rows(&row["bundleItems"]).is_empty()
        || rows(&row["metadata"])
            .iter()
            .any(|m| m["type"] == "NON_PURCHASABLE_ITEM")
        || row["unlockable"] == false
        || row["purchasableByIp"] == false
    {
        return Err(Error::reject("官方商城显示当前账号无法单独购买这款炫彩。"));
    }
    if row["minimumLevel"].as_u64().is_some_and(|l| level < l)
        || row["maximumLevel"]
            .as_u64()
            .is_some_and(|l| l > 0 && level >= l)
    {
        return Err(Error::reject("账号等级不符合商城购买条件。"));
    }
    let cost = row["sale"]["ip"]
        .as_u64()
        .filter(|n| *n > 0)
        .or(row["ip"].as_u64());
    if cost != Some(item.price) || item.price == 0 {
        return Err(Error::reject("官方商城的精粹价格已变，请刷新后确认。"));
    }
    if balance.is_some_and(|b| b < item.price) {
        return Err(Error::reject("官方商城显示蓝色精粹余额不足。"));
    }
    let mut line = json!({"inventoryType":item.inventory_type,"itemId":item.item_id,"ipCost":item.price,"rpCost":null,"quantity":1});
    for (ty, field) in [
        ("CATALOG_ENTRY_ID", "catalogEntryId"),
        ("STORE_ID", "storeId"),
    ] {
        if let Some(m) = rows(&row["metadata"])
            .iter()
            .find(|m| m["type"] == ty && !m["value"].is_null())
        {
            line[field] = m["value"].clone();
        }
    }
    Ok(line)
}
pub fn prepare(net: &Network, s: &Session, item: &Item) -> Result<Payment> {
    let path = format!(
        "/lol-purchase-widget/v1/purchasable-item?inventoryType={}&itemId={}",
        item.inventory_type, item.item_id
    );
    let quote = match net.lcu(&s.connection, &path, None) {
        Err(e) if matches!(e.upstream, Some(404 | 405)) => net.lcu(
            &s.connection,
            &format!(
                "/lol-purchase-widget/v1/purchasable-items/{}",
                item.inventory_type
            ),
            Some(&json!([item.item_id])),
        )?,
        v => v?,
    };
    if let Some(order) = widget_order(&quote, item)? {
        return Ok(Payment::Widget(order));
    }
    let store = net.store(s)?;
    for category in CATEGORIES {
        let page = store.category(category)?;
        let mut found = rows(&page["catalog"]).iter().filter(|r| item.matches(r));
        let Some(row) = found.next() else { continue };
        if found.next().is_some() {
            return Err(Error::reject("商城返回了重复商品，请刷新后重试。"));
        }
        if row["ip"].as_u64().unwrap_or(0) == 0 && row["sale"]["ip"].as_u64().unwrap_or(0) == 0 {
            continue;
        }
        let line = store_line(row, item, s.level, page["player"]["ip"].as_u64())?;
        let order = json!({"accountId":store.account,"items":[line]});
        return Ok(Payment::Storefront(store, order));
    }
    Err(Error::reject("官方商城当前未列出这款炫彩的单件精粹报价。"))
}
pub fn confirmed(result: &Value, item: &Item, store: bool) -> bool {
    let has_id = |id: &Value| {
        id.as_u64().is_some_and(|n| n > 0) || id.as_str().is_some_and(|s| !s.is_empty())
    };
    result["waitForRMS"] != true
        && rows(&result["transactions"]).iter().any(|t| {
            if store {
                t["itemId"].as_u64() == Some(item.item_id)
                    && (t["inventoryType"].is_null() || t["inventoryType"] == item.inventory_type)
                    && has_id(&t["id"])
            } else {
                item.matches(&t["itemKey"]) && has_id(&t["transactionId"])
            }
        })
}
