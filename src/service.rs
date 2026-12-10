use crate::{
    catalog::{self, Meta},
    checkout::{self, Payment},
    client::{Connection, Network, Session},
    types::*,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

struct AssetIndex {
    connection: Connection,
    data: Arc<HashMap<u64, Meta>>,
}
type Pictures = (Connection, HashMap<String, String>);
#[derive(Clone, Copy, PartialEq)]
enum Receipt {
    Pending,
    Confirmed,
}
#[derive(Default)]
struct Ownership {
    orders: HashMap<String, Receipt>,
    storefront: HashSet<String>,
}
pub struct Service {
    net: Network,
    assets: Mutex<Option<AssetIndex>>,
    pictures: Mutex<Option<Pictures>>,
    accounts: Mutex<HashMap<String, Ownership>>,
    ordering: Mutex<()>,
}
impl Ownership {
    fn reconcile(&mut self, it: &mut Item) {
        if it.owned {
            self.orders.remove(&it.key);
            self.storefront.remove(&it.key);
        } else if self.storefront.contains(&it.key)
            || self.orders.get(&it.key) == Some(&Receipt::Confirmed)
        {
            it.owned = true;
            if self.orders.contains_key(&it.key) {
                self.orders.insert(it.key.clone(), Receipt::Confirmed);
            }
        }
        it.pending = !it.owned && self.orders.get(&it.key) == Some(&Receipt::Pending);
    }
}
fn balance(v: &Value) -> Option<u64> {
    ["lol_blue_essence", "IP", "ip", "BE"]
        .iter()
        .find_map(|k| v[*k].as_u64())
}
impl Service {
    pub fn new() -> Result<Self> {
        Ok(Self {
            net: Network::new()?,
            assets: Mutex::new(None),
            pictures: Mutex::new(None),
            accounts: Mutex::default(),
            ordering: Mutex::new(()),
        })
    }
    fn meta(&self, c: &Connection) -> Arc<HashMap<u64, Meta>> {
        let mut cache = self.assets.lock().unwrap();
        if let Some(a) = cache.as_ref().filter(|a| a.connection == *c) {
            return Arc::clone(&a.data);
        }
        let get = |p| self.net.lcu(c, p, None);
        let Ok(skins) = get("/lol-game-data/assets/v1/skins.json") else {
            return Arc::default();
        };
        let champions = get("/lol-game-data/assets/v1/champion-summary.json");
        let data = Arc::new(catalog::metadata(
            &skins,
            champions.as_ref().unwrap_or(&Value::Null),
        ));
        if champions.is_ok() {
            *cache = Some(AssetIndex {
                connection: c.clone(),
                data: Arc::clone(&data),
            })
        }
        data
    }
    fn load(&self, s: &Session, sync: bool) -> Result<(Vec<Item>, Option<u64>)> {
        let get = |path| self.net.lcu(&s.connection, path, None);
        let (catalog, meta, skins, chromas, wallet, store_owned) = std::thread::scope(|scope| {
            let cat = scope.spawn(|| get("/lol-store/v1/catalog"));
            let meta = scope.spawn(|| self.meta(&s.connection));
            let skins = scope.spawn(|| {
                catalog::owned_ids(
                    get("/lol-inventory/v2/inventory/CHAMPION_SKIN")
                        .ok()
                        .as_ref(),
                )
            });
            let chromas = scope.spawn(|| {
                catalog::owned_ids(get("/lol-inventory/v2/inventory/CHROMA").ok().as_ref())
            });
            let wallet = scope.spawn(|| {
                get("/lol-inventory/v1/wallet/lol_blue_essence")
                    .ok()
                    .as_ref()
                    .and_then(balance)
                    .or_else(|| {
                        get("/lol-inventory/v1/wallet/IP")
                            .ok()
                            .as_ref()
                            .and_then(balance)
                    })
            });
            let synced = if sync {
                checkout::storefront_owned(&self.net, s).ok()
            } else {
                None
            };
            (
                cat.join().unwrap(),
                meta.join().unwrap(),
                skins.join().unwrap(),
                chromas.join().unwrap(),
                wallet.join().unwrap(),
                synced,
            )
        });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let mut items = catalog::catalog(&catalog?, &meta, skins.as_ref(), chromas.as_ref(), now)?;
        let mut accounts = self.accounts.lock().unwrap();
        let record = accounts.entry(s.account.clone()).or_default();
        if let Some(ids) = store_owned {
            record.storefront = ids
        }
        for it in &mut items {
            record.reconcile(it)
        }
        Ok((items, wallet))
    }
    pub fn shop(&self, sync: bool) -> Result<Value> {
        let s = self.net.session()?;
        let (items, wallet) = self.load(&s, sync)?;
        let images = items
            .iter()
            .filter(|i| !i.asset.is_empty())
            .map(|i| (i.key.clone(), i.asset.clone()))
            .collect();
        *self.pictures.lock().unwrap() = Some((s.connection, images));
        Ok(json!({"account":s.account,"player":s.player,"balance":wallet,"items":items}))
    }
    pub fn picture(&self, key: &str) -> Result<(&'static str, Vec<u8>)> {
        let (c, path) = self
            .pictures
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|(c, map)| Some((c.clone(), map.get(key)?.clone())))
            .ok_or_else(|| Error::new(404, "无预览图。"))?;
        let name = path.to_ascii_lowercase();
        let mime = if name.ends_with(".png") {
            "image/png"
        } else if name.ends_with(".webp") {
            "image/webp"
        } else if name.ends_with(".jpg") || name.ends_with(".jpeg") {
            "image/jpeg"
        } else {
            return Err(Error::new(404, "无预览图。"));
        };
        if !name.starts_with("/lol-game-data/assets/")
            || name.contains("..")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_ .-".contains(&b))
        {
            return Err(Error::new(404, "无预览图。"));
        }
        Ok((mime, self.net.image(&c, &path)?))
    }
    pub fn show(&self) -> Result<Value> {
        self.net.lcu(
            &self.net.session()?.connection,
            "/riotclient/ux-show",
            Some(&json!({})),
        )?;
        Ok(json!({"message":"已请求显示游戏客户端。"}))
    }
    pub fn checkout(&self, input: &Order, submit: bool) -> Result<Value> {
        let _guard = if submit {
            Some(
                self.ordering
                    .try_lock()
                    .map_err(|_| Error::reject("已有购买正在处理，请稍候。"))?,
            )
        } else {
            None
        };
        let s = self.net.session()?;
        if input.account != s.account {
            return Err(Error::reject("游戏账号已切换，请刷新商品列表。"));
        }
        let (items, wallet) = self.load(&s, false)?;
        let item = items
            .into_iter()
            .find(|i| i.key == input.key && i.price == input.price)
            .ok_or_else(|| Error::reject("商品已下架或价格已变，请刷新。"))?;
        if item.owned {
            return Err(Error::reject("你已经拥有这款炫彩。"));
        }
        if item.pending {
            return Err(Error::reject("已有订单待核对，请先核对藏品。"));
        }
        if item.needs_skin {
            return Err(Error::reject("需要先拥有对应的基础皮肤。"));
        }
        if wallet.is_some_and(|b| b < item.price) {
            return Err(Error::reject("可用蓝色精粹不足。"));
        }
        let payment = checkout::prepare(&self.net, &s, &item)?;
        if !submit {
            return Ok(json!({"available":true}));
        }
        if self.net.session()?.account != s.account {
            return Err(Error::reject("账号已切换，请刷新。"));
        }
        let mark = |state| {
            let mut map = self.accounts.lock().unwrap();
            let orders = &mut map.entry(s.account.clone()).or_default().orders;
            if let Some(v) = state {
                orders.insert(item.key.clone(), v);
            } else {
                orders.remove(&item.key);
            }
        };
        mark(Some(Receipt::Pending));
        let store = matches!(payment, Payment::Storefront(..));
        let reply = match payment {
            Payment::Widget(body) => self.net.lcu(
                &s.connection,
                "/lol-purchase-widget/v2/purchaseItems",
                Some(&body),
            ),
            Payment::Storefront(store, body) => store.purchase(&body),
        };
        let reply = reply.map_err(|e| {
            if e.upstream
                .is_some_and(|n| (400..500).contains(&n) && n != 408)
            {
                mark(None);
                Error::reject(e.message)
            } else {
                Error {
                    uncertain: true,
                    ..Error::reject("订单结果暂未确认，请核对藏品，避免重复购买。")
                }
            }
        })?;
        let confirmed = checkout::confirmed(&reply, &item, store);
        let message = if confirmed {
            mark(Some(Receipt::Confirmed));
            format!("已购买「{}」", item.name)
        } else {
            "订单已提交，等待游戏客户端确认到账。".into()
        };
        Ok(json!({"confirmed":confirmed,"message":message}))
    }
}
