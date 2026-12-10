// 开发验收：只连接临时的本机模拟客户端。需要 Node.js 和 openssl。
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:https';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { copyFile, mkdir, mkdtemp, readFile, readdir, writeFile, rm } from 'node:fs/promises';
import { setTimeout as delay } from 'node:timers/promises';
import { runBatch } from '../web/batch.mjs';

test('独立 EXE：目录、单件报价、跨站拦截、批量中断和库存延迟', async t => {
  const dir = await mkdtemp(path.join(os.tmpdir(), '精粹模拟客户端-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = path.join(dir, 'test.key'), cert = path.join(dir, 'test.crt');
  execFileSync('openssl', ['req','-x509','-newkey','rsa:2048','-nodes','-days','1',
    '-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',key,'-out',cert], {stdio:'ignore'});
  const ids = [104029,104030];
  const logs = [];
  const lcu = createServer({key:await readFile(key), cert:await readFile(cert)}, async (req,res) => {
    const url = new URL(req.url,'https://localhost');
    let answer = [];
    if (url.pathname === '/lol-summoner/v1/current-summoner') answer = {puuid:'fixture',accountId:'12345678901234567890',gameName:'模拟账号',summonerLevel:50};
    else if (url.pathname.endsWith('/wallet/lol_blue_essence')) answer = {lol_blue_essence:8000 - logs.length*2000};
    else if (url.pathname.endsWith('/catalog')) answer = ids.map(itemId=>({itemId,inventoryType:'CHROMA',prices:[{currency:'IP',cost:2000}]}));
    else if (url.pathname.endsWith('/champion-summary.json')) answer = [{id:104,name:'法外狂徒'}];
    else if (url.pathname.endsWith('/skins.json')) answer = {'104025':{id:104025,isBase:false,name:'战斗教授 格雷福斯',chromas:ids.map(id=>({id,name:`测试炫彩 ${id}`}))}};
    else if (url.pathname.endsWith('/inventory/CHAMPION_SKIN')) answer = [{itemId:104025,owned:true,quantity:1}];
    else if (url.pathname.endsWith('/purchasable-item')) {
      const itemKey = {inventoryType:'CHROMA',itemId:Number(url.searchParams.get('itemId'))};
      answer = {item:itemKey,purchaseOptions:[{priceDetails:[{itemKey,price:{price:2000,currencyType:'IP',purchasable:true}}]}]};
    } else if (url.pathname.endsWith('/purchaseItems')) {
      let body='';for await (const part of req) body+=part;
      const line=JSON.parse(body).items[0];
      logs.push(line);
      answer={waitForRMS:line.itemKey.itemId===ids[1],transactions:[{itemKey:line.itemKey,transactionId:'test-only'}]};
    }
    res.setHeader('Content-Type','application/json');res.end(JSON.stringify(answer));
  });
  lcu.listen(0,'127.0.0.1');await once(lcu,'listening');
  const lock = path.join(dir,'lockfile');
  await writeFile(lock,`LeagueClient:${process.pid}:${lcu.address().port}:fixture-only:https`);
  const portFinder = net.createServer().listen(0,'127.0.0.1');
  await once(portFinder,'listening');const port=portFinder.address().port;
  await new Promise(resolve=>portFinder.close(resolve));
  const origin=`http://127.0.0.1:${port}`;
  const standalone=path.join(dir,'仅单个 EXE');
  await mkdir(standalone);
  const exe=path.join(standalone,'英雄联盟精粹商店.exe');
  await copyFile(fileURLToPath(new URL('../英雄联盟精粹商店.exe',import.meta.url)),exe);
  const environment = {...process.env,LOL_STORE_PORT:String(port),LOL_CLIENT_LOCKFILE:lock};
  for (const k of Object.keys(environment)) if (k.toLowerCase()==='path') delete environment[k];
  environment.Path=path.join(process.env.SystemRoot,'System32');
  const options={cwd:standalone,windowsHide:true,stdio:'ignore',env:environment};
  const child=spawn(exe,['--no-browser'],options);
  try {
    let ready=false;
    for(let i=0;i<80;i++){
      if(child.exitCode!==null) throw Error(`EXE 启动退出 ${child.exitCode}`);
      try { ready=(await (await fetch(origin+'/api/health')).json()).implementation==='rust'; } catch {}
      if(ready)break;await delay(100);
    }
    assert.ok(ready);
    const repeat=spawn(exe,['--no-browser'],options);assert.equal((await once(repeat,'exit'))[0],0);
    for(const file of ['index.html','app.js','style.css','batch.mjs']){
      const data=await (await fetch(origin+(file==='index.html'?'/':'/'+file))).arrayBuffer();
      assert.deepEqual(Buffer.from(data),await readFile(new URL('../web/'+file,import.meta.url)));
    }
    const shop=await (await fetch(origin+'/api/shop?syncOwnership=1')).json();
    assert.equal(shop.player,'模拟账号');assert.equal(shop.items.length,2);
    assert.equal(shop.items[0].champion,'法外狂徒');assert.equal(shop.items[0].needsSkin,false);
    const api=async (route,order,from=origin)=>{
      const response=await fetch(origin+route,{method:'POST',headers:{origin:from,'Content-Type':'application/json'},body:JSON.stringify(order)});
      return {status:response.status,...await response.json()};
    };
    const orders=shop.items.map(it=>({account:shop.account,key:it.key,price:it.price}));
    assert.equal((await api('/api/buy',orders[0],'https://example.org')).status,403);
    assert.equal((await api('/api/buy',{...orders[0],price:1})).status,409);
    assert.equal((await api('/api/quote',orders[0])).available,true);
    assert.equal(logs.length,0);
    const controller=new AbortController();
    const end=await runBatch(orders,{signal:controller.signal,submit:o=>api('/api/buy',o),
      report:(_,state)=>{if(state==='waiting')controller.abort();}});
    assert.equal(end,'stopped');assert.equal(logs.length,1);
    assert.equal(logs[0].quantity,1);assert.equal(logs[0].purchaseCurrencyInfo.currencyType,'IP');
    const after=await (await fetch(origin+'/api/shop')).json();
    assert.equal(after.items[0].owned,true);assert.equal(after.items[1].owned,false);
    assert.equal((await api('/api/buy',orders[0])).status,409);assert.equal(logs.length,1);
    assert.equal((await api('/api/buy',{...orders[1],account:'other-account'})).status,409);
    assert.equal((await api('/api/buy',orders[1])).confirmed,false);
    const pending=(await (await fetch(origin+'/api/shop')).json()).items[1];
    assert.equal(pending.owned,false);assert.equal(pending.pending,true);
    assert.equal((await api('/api/buy',orders[1])).status,409);assert.equal(logs.length,2);
    assert.deepEqual(await readdir(standalone),['英雄联盟精粹商店.exe']);
  } finally {
    if(child.exitCode===null && child.signalCode===null){const done=once(child,'exit');child.kill();await done;}
    lcu.closeAllConnections();await new Promise(resolve=>lcu.close(resolve));
  }
});
