use super::{catalog, checkout, types::*};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

fn listing() -> Value {
    json!({"itemId":104029,"inventoryType":"CHAMPION_SKIN","subInventoryType":"RECOLOR","active":true,
    "localizations":{"zh_CN":{"name":"战斗教授 格雷福斯 梦魇"}},"prices":[{"currency":"RP","cost":2000}],
    "sale":{"prices":[{"currency":"IP","cost":2000}]}})
}
fn item() -> Item {
    catalog::catalog(&json!([listing()]), &HashMap::new(), None, None, 0)
        .unwrap()
        .remove(0)
}
fn choice(price: Value) -> Value {
    let key = json!({"inventoryType":"CHAMPION_SKIN","itemId":104029});
    json!({"item":key,"purchaseOptions":[{"priceDetails":[{"itemKey":key,"price":price}]}]})
}
#[test]
fn current_sale_metadata_and_owned() {
    let skin = json!({"a":{"id":104025,"name":"战斗教授 格雷福斯","chromas":[{"id":104029,"name":"梦魇"}]}});
    let info = catalog::metadata(&skin, &json!([{"id":104,"name":"法外狂徒"}]));
    let mut ordinary = listing();
    ordinary["itemId"] = json!(7);
    ordinary["subInventoryType"] = Value::Null;
    let mut expired = listing();
    expired["itemId"] = json!(8);
    expired["sale"]["endDate"] = json!("2020-01-01T00:00:00Z");
    let items = catalog::catalog(
        &json!([ordinary, expired, listing()]),
        &info,
        Some(&HashSet::new()),
        Some(&HashSet::from([104029])),
        1_800_000_000_000,
    )
    .unwrap();
    assert_eq!(items.len(), 1);
    let i = &items[0];
    assert_eq!(i.price, 2000);
    assert_eq!(i.champion, "法外狂徒");
    assert!(i.needs_skin && i.owned);
}
#[test]
fn widget_single_currency_and_price() {
    let i = item();
    let price = json!({"currencyType":"lol_blue_essence","price":2000,"purchasable":true});
    let order = checkout::widget_order(&choice(price.clone()), &i)
        .unwrap()
        .unwrap();
    assert_eq!(order["items"][0]["purchaseCurrencyInfo"], price);
    let mut denied = price.clone();
    denied["purchasable"] = json!(false);
    assert_eq!(checkout::widget_order(&choice(denied), &i).unwrap(), None);
    for (field, change) in [("currencyType", json!("RP")), ("price", json!(3000))] {
        let mut p = price.clone();
        p[field] = change;
        assert!(checkout::widget_order(&choice(p), &i).is_err());
    }
    let mut multiple = choice(price);
    let detail = multiple["purchaseOptions"][0]["priceDetails"][0].clone();
    multiple["purchaseOptions"][0]["priceDetails"]
        .as_array_mut()
        .unwrap()
        .push(detail);
    assert!(checkout::widget_order(&multiple, &i).is_err());
}
#[test]
fn official_store_only_exact_item_and_be() {
    let i = item();
    let row = json!({"itemId":104029,"inventoryType":"CHAMPION_SKIN","rp":2000,"sale":{"ip":2000},"metadata":[{"type":"STORE_ID","value":"cn"}]});
    assert_eq!(
        checkout::store_line(&row, &i, 40, Some(4000)).unwrap(),
        json!({
        "itemId":104029,"inventoryType":"CHAMPION_SKIN","ipCost":2000,"rpCost":null,"quantity":1,"storeId":"cn"})
    );
    for (field, change) in [
        ("itemId", json!(104030)),
        ("sale", json!({"ip":3000})),
        ("owned", json!(true)),
        ("requirements", json!([{}])),
        ("minimumLevel", json!(50)),
        ("metadata", json!([{"type":"NON_PURCHASABLE_ITEM"}])),
    ] {
        let mut bad = row.clone();
        bad[field] = change;
        assert!(checkout::store_line(&bad, &i, 40, Some(8000)).is_err());
    }
    assert!(checkout::store_line(&row, &i, 40, Some(500)).is_err());
}
#[test]
fn receipt_requires_matching_transaction() {
    let i = item();
    let mut txn = json!({"transactions":[{"id":"mock","itemId":104029}]});
    assert!(checkout::confirmed(&txn, &i, true));
    assert!(!checkout::confirmed(&txn, &i, false));
    txn["waitForRMS"] = json!(true);
    assert!(!checkout::confirmed(&txn, &i, true));
    txn["waitForRMS"] = json!(false);
    txn["transactions"][0]["itemId"] = json!(104030);
    assert!(!checkout::confirmed(&txn, &i, true));
}
