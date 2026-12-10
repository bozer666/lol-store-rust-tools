import { runBatch } from './batch.mjs';

const $ = id => document.getElementById(id);
const number = n => n.toLocaleString('zh-CN');
let shop, selected, tab = 'all', hero, loading = false, buying = false;
let groupItems = [], batchDraft, controller, selectionAccount;
let refreshVersion = 0;
const picked = new Map();
const sortNames = new Intl.Collator('zh-CN', { numeric: true });
const phaseLabels = {waiting:'等待 2 秒', submitting:'提交中', bought:'已购买', pending:'待核对', failed:'失败'};
const groupName = item => item.champion || `英雄 ${Math.floor(item.itemId / 1000)}`;
const totalCost = rows => rows.reduce((sum, row) => sum + row.price, 0);
function status(title, detail) {
  $('state').hidden = !title;
  $('stateTitle').textContent = title || '';
  $('stateBody').textContent = detail || '';
}
function notice(message) {
  $('notice').textContent = message;
  $('notice').hidden = !message;
}
function blocked(item) {
  if (item.owned) return '已拥有';
  if (item.pending) return '订单待核对';
  if (item.needsSkin) return '需拥有基础皮肤';
  if (shop.balance !== null && shop.balance < item.price) return '精粹不足';
  return '';
}
function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text) node.textContent = text;
  if (className) node.className = className;
  return node;
}
function card(item) {
  const node = element('article', '', 'card'), art = element('div', '', 'art');
  const check = element('input');
  check.type = 'checkbox';
  check.setAttribute('aria-label', `勾选${item.name}`);
  check.checked = picked.has(item.key);
  check.disabled = buying || Boolean(blocked(item));
  check.onchange = () => {
    if (check.checked) picked.set(item.key, item);
    else picked.delete(item.key);
    node.classList.toggle('picked', check.checked);
    updateSelection();
  };
  const pickLabel = element('label', '', 'card-pick');
  pickLabel.append(check);
  node.classList.toggle('picked', check.checked);
  const gem = element('span', '', 'crystal');
  gem.setAttribute('aria-hidden', 'true');
  art.append(gem);
  if (item.image) {
    const img = element('img');
    img.alt = ''; img.loading = 'lazy'; img.src = item.image;
    art.replaceChildren(img);
    img.onerror = () => art.replaceChildren(gem);
  }
  const body = element('div', '', 'card-body');
  const reason = blocked(item);
  const button = element('button', reason ? `${number(item.price)} · ${reason}` : `兑换 · ${number(item.price)} 精粹`);
  button.disabled = Boolean(reason) || buying;
  button.onclick = async () => {
    const order = { key: item.key, price: item.price, account: shop.account };
    selected = order;
    $('orderName').textContent = item.name;
    $('orderCost').textContent = `${number(item.price)} 精粹`;
    $('confirm').returnValue = '';
    $('orderTitle').textContent = '核对精粹报价';
    $('quoteState').textContent = '正在查询当前账号的付款选项…';
    $('pay').hidden = false;
    $('pay').disabled = true;
    $('confirm').showModal();
    try {
      await post('/api/quote', order);
      if (selected !== order || !$('confirm').open) return;
      $('orderTitle').textContent = '兑换这款炫彩？';
      $('quoteState').textContent = '已核对单件精粹报价。点击确认后将从当前账号扣除蓝色精粹。';
      $('pay').disabled = false;
    } catch (e) {
      if (selected !== order || !$('confirm').open) return;
      $('orderTitle').textContent = '暂时无法在网页兑换';
      $('quoteState').textContent = e.message;
      $('pay').hidden = true;
    }
  };
  body.append(element('small', item.champion || item.skin || '炫彩皮肤'), element('h3', item.name), button);
  node.append(pickLabel, art, body);
  return node;
}
function render() {
  if (!shop) return;
  const term = $('search').value.trim().toLowerCase();
  const rows = shop.items.filter(item => (tab === 'all' || (tab === 'buy' ? !blocked(item) : item.owned)) &&
    `${groupName(item)} ${item.skin} ${item.name}`.toLowerCase().includes(term));
  const groups = new Map();
  for (const item of rows) {
    const name = groupName(item);
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name).push(item);
  }
  const heroes = [...groups.keys()].sort(sortNames.compare);
  if (heroes.length && !groups.has(hero)) hero = heroes[0];
  groupItems = groups.get(hero) || [];
  $('heroList').replaceChildren(...heroes.map(name => {
    const button = element('button', name);
    button.append(element('small', String(groups.get(name).length)));
    button.setAttribute('aria-pressed', String(name === hero));
    button.onclick = () => {
      hero = name;
      render();
      $('heroList').querySelector('[aria-pressed=true]')?.focus({preventScroll:true});
    };
    return button;
  }));
  $('heroName').textContent = hero || '';
  $('heroCount').textContent = String(groups.size);
  $('groupCount').textContent = `${groupItems.length} 款炫彩`;
  $('catalog').hidden = !rows.length;
  $('count').textContent = String(rows.length);
  $('grid').replaceChildren(...groupItems.map(card));
  updateSelection();
  if (rows.length) status('');
  else if (!shop.items.length) status('当前没有精粹炫彩', '客户端当前商店目录中没有在售的蓝色精粹炫彩。');
  else status('没有符合条件的炫彩', '试试其他关键词，或切换到全部炫彩。');
}
function updateSelection() {
  const eligible = groupItems.filter(item => !blocked(item));
  const selectedCount = eligible.filter(item => picked.has(item.key)).length;
  $('pickGroup').checked = eligible.length > 0 && selectedCount === eligible.length;
  $('pickGroup').indeterminate = selectedCount > 0 && selectedCount < eligible.length;
  $('pickGroup').disabled = buying || !eligible.length;
  const sum = totalCost([...picked.values()]);
  const overBudget = shop?.balance != null && sum > shop.balance;
  $('selectionSummary').textContent = `已勾选 ${picked.size} 款 · ${number(sum)} 蓝色精粹${overBudget ? '（余额不足）' : ''}`;
  $('batchPanel').hidden = !shop && !$('batchStatus').textContent;
  $('clearSelection').disabled = buying || !picked.size;
  $('batchBuy').disabled = buying || !shop || !picked.size || overBudget;
  $('batchBuy').hidden = Boolean(controller);
  $('stopBatch').hidden = !controller;
}
$('pickGroup').onchange = () => {
  for (const item of groupItems.filter(row => !blocked(row))) {
    if ($('pickGroup').checked) picked.set(item.key, item);
    else picked.delete(item.key);
  }
  render();
};
$('clearSelection').onclick = () => { picked.clear(); render(); };
async function api(route, options) {
  const response = await fetch(route, options);
  const data = await response.json();
  if (route === '/api/quote' && response.status === 404) throw new Error('请关闭旧的商店服务窗口，重新启动新版商店以加载报价核验功能。');
  if (!response.ok) throw Object.assign(new Error(data.message || '读取失败，请重试。'), { uncertain: data.uncertain, status: response.status });
  return data;
}
const post = (route, body) => api(route, { method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body) });
function applyPurchase(account, key, confirmed) {
  if (shop?.account !== account) return;
  const item = shop.items.find(row => row.key === key);
  if (!item) return;
  if (confirmed) item.owned = true;
  item.pending = !item.owned;
  picked.delete(key);
  render();
}
async function refresh(syncOwnership = false) {
  if ((loading && !syncOwnership) || buying || $('confirm').open || $('batchConfirm').open) return;
  const version = ++refreshVersion;
  loading = true;
  $('refresh').disabled = true;
  $('refresh').textContent = '读取中…';
  try {
    const sync = syncOwnership || tab === 'owned' || shop?.items.some(item => item.pending);
    const next = await api(sync ? '/api/shop?syncOwnership=1' : '/api/shop');
    if (version !== refreshVersion || buying || $('confirm').open || $('batchConfirm').open) return;
    shop = next;
    if (selectionAccount !== shop.account) {
      picked.clear();
      $('batchStatus').textContent = '';
      $('batchDetails').hidden = $('batchProgress').hidden = true;
      $('batchLog').replaceChildren();
      selectionAccount = shop.account;
    }
    const current = new Map(shop.items.map(item => [item.key,item]));
    for (const [key, previous] of picked) {
      const item = current.get(key);
      if (!item || blocked(item) || previous.price !== item.price) picked.delete(key);
      else picked.set(key, item);
    }
    $('client').textContent = shop.player;
    $('client').classList.add('online');
    $('balance').textContent = shop.balance === null ? '未知' : number(shop.balance);
    render();
  } catch (err) {
    if (version !== refreshVersion || buying || $('confirm').open || $('batchConfirm').open) return;
    shop = null;
    $('client').textContent = '客户端未连接'; $('client').classList.remove('online');
    $('balance').textContent = '—'; $('count').textContent = '';
    $('grid').replaceChildren(); $('catalog').hidden = true;
    groupItems = [];
    updateSelection();
    status('等候游戏客户端', err.message === 'Failed to fetch' ? '本地服务已断开，请重新启动商店。' : err.message);
  } finally {
    if (version === refreshVersion) {
      loading = false; $('refresh').disabled = false; $('refresh').textContent = '↻ 刷新商店';
    }
  }
}
$('confirm').addEventListener('close', async () => {
  const order = selected; selected = null;
  if ($('confirm').returnValue !== 'buy' || !order || buying) return;
  buying = true; render(); notice('正在向游戏客户端提交订单…');
  try {
    const result = await api('/api/buy', { method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(order) });
    applyPurchase(order.account, order.key, result.confirmed === true);
    notice(result.message);
  } catch (e) {
    if (e.uncertain || !e.status) applyPurchase(order.account, order.key, false);
    notice(e.message === 'Failed to fetch' ? '网络中断，请先在游戏内核对订单。' : e.message);
  } finally { buying = false; render(); await refresh(true); }
});
$('batchBuy').onclick = () => {
  if (buying || !shop || !picked.size) return;
  batchDraft = { account:shop.account, items:[...picked.values()] };
  $('batchTotal').textContent = `共 ${picked.size} 款，合计 ${number(totalCost(batchDraft.items))} 蓝色精粹`;
  $('reviewItems').replaceChildren(...batchDraft.items.map(item => element('li', `${item.name} · ${number(item.price)}`)));
  $('batchConfirm').returnValue = '';
  $('batchConfirm').showModal();
};
$('stopBatch').onclick = () => {
  controller?.abort();
  $('stopBatch').disabled = true;
  $('batchStatus').textContent = '正在中断，已发出的订单将保留其回执。';
};
$('batchConfirm').addEventListener('close', async () => {
  const draft = batchDraft;
  batchDraft = null;
  if ($('batchConfirm').returnValue !== 'buy' || !draft || buying) return;
  controller = new AbortController();
  buying = true;
  render();
  notice('');
  const { items, account } = draft;
  const progress = $('batchProgress');
  progress.max = items.length;
  progress.value = 0;
  progress.hidden = $('batchDetails').hidden = false;
  $('stopBatch').disabled = false;
  const entries = items.map(item => element('li', `${item.name} · 未提交`));
  $('batchLog').replaceChildren(...entries);
  let bought = 0, attempted = 0;
  let lastMessage = '';
  try {
    const end = await runBatch(items, {
      signal: controller.signal,
      submit: async item => {
        try { return await post('/api/buy', {account, key:item.key, price:item.price}); }
        catch (error) {
          if (!error.status) throw Object.assign(new Error('连接中断，订单结果待核对。'), { uncertain:true });
          throw error;
        }
      },
      report: (index, phase, message) => {
        const item = items[index];
        lastMessage = message || '';
        entries[index].textContent = `${item.name} · ${phaseLabels[phase]}${message && phase !== 'bought' ? `：${message}` : ''}`;
        $('batchStatus').textContent = `第 ${index + 1}/${items.length} 件 · ${item.name} · ${phaseLabels[phase]}`;
        if (phase === 'waiting' || phase === 'submitting') return;
        attempted++;
        progress.value = attempted;
        if (phase === 'bought') bought++;
        if (phase === 'bought' || phase === 'pending') {
          applyPurchase(account, item.key, phase === 'bought');
        }
      }
    });
    for (let index = attempted; index < entries.length; index++) entries[index].textContent = `${items[index].name} · 未提交`;
    const title = {complete:'购买完成', stopped:'已中断', failed:'购买失败，已停止', pending:'订单待核对，已停止'}[end];
    $('batchStatus').textContent = `${title} · 已购买 ${bought}/${items.length} 件，未提交 ${items.length - attempted} 件${end === 'failed' || end === 'pending' ? `。${lastMessage}` : ''}`;
  } finally {
    controller = null;
    buying = false;
    render();
    await refresh(true);
  }
});
document.querySelectorAll('[data-tab]').forEach(button => button.onclick = () => {
  tab = button.dataset.tab;
  document.querySelectorAll('[data-tab]').forEach(b => b.setAttribute('aria-pressed', String(b === button)));
  render();
  if (tab === 'owned') void refresh(true);
});
$('search').oninput = render;
$('refresh').onclick = () => refresh(true);
window.addEventListener('pagehide', () => controller?.abort());
refresh(true);
setInterval(() => { if (document.visibilityState === 'visible') refresh(); }, 30000);
