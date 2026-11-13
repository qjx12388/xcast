// Loaded by playwright-cli in the disposable registry acceptance stack.
async (page) => {
 const fixture = __XCAST_FIXTURE__;
 const errors = [];
 page.on('pageerror', e => errors.push(e.message));
 const assert = (ok, message) => { if (!ok) throw new Error(message); };
 const ready = () => page.locator('#content[aria-busy="false"]').waitFor();
 const nav = async text => { await page.locator('#nav').getByRole('button',{name:text,exact:true}).click(); await ready(); };
 const login = async operator => {
  await page.locator('#session').click();
  if (operator) {
   if (!await page.locator('#login details').evaluate(d=>d.open)) await page.locator('#login summary').click();
   await page.locator('#login input[name=token]').fill(fixture.operator);
  } else {
   await page.locator('#login input[name=email]').fill('portal-developer@example.invalid');
   await page.locator('#login input[name=password]').fill(fixture.password);
  }
  await page.locator('#login button[type=submit]').click();
  await page.locator('#login').waitFor({state:'hidden'}); await ready();
 };
 const logout = async () => { await page.locator('#session').click(); await page.locator('#session').filter({hasText:'Sign in'}).waitFor(); await ready(); };
 const decision = async (card, action) => {
  await card.getByRole('button',{name:action,exact:true}).click();
  await page.locator('#decision textarea').fill('Inspected immutable browser acceptance fixture');
  await page.locator('#decision button[type=submit]').click();
  await page.locator('#decision').waitFor({state:'hidden'}); await ready();
 };
 await page.goto(fixture.base+'/store'); await ready();
 await page.locator('#language').selectOption('en'); await ready();
 let minted;
 page.on('response', async response => { if(response.url().endsWith('/v1/login') && response.ok()) minted=(await response.json()).token; });
 await login(false);
 await nav('Developer profile');
 const unsafe = '<img src=x onerror="window.xcastInjected=true">';
 await page.locator('#content input[name=display_name]').fill(unsafe);
 await page.locator('#content input[name=website]').fill('https://example.invalid');
 await page.locator('#content button[type=submit]').click();
 await page.locator('#notice').filter({hasText:'Saved.'}).waitFor();
 const identity = await (await page.request.get(fixture.base+'/v1/store/portal/me',{headers:{Authorization:'Bearer '+minted}})).json();
 await nav('Submit extension');
 await page.locator('#content input[name=name]').fill('portal-fixture');
 await page.locator('#content input[name=image]').fill(fixture.registry+'/publishers/'+identity.account_id+'/portal-fixture@sha256:'+'ab'.repeat(32));
 await page.locator('#content button[type=submit]').click();
 await page.locator('#content article').filter({hasText:'portal-fixture'}).waitFor(); await ready();
 assert(await page.locator('#content .badge').first().textContent()==='Pending review','submission must await review');
 await page.screenshot({path:fixture.output+'/developer-pending.png',fullPage:true});
 await logout();
 assert(minted, 'password login did not return session');
 const revoked=await page.request.get(fixture.base+'/v1/store/portal/me',{headers:{Authorization:'Bearer '+minted}});
 assert(revoked.status()===401,'password session was not revoked on logout');
 await login(true); await nav('Submissions');
 let card=page.locator('#content article').filter({hasText:'portal-fixture'});
 await card.getByRole('button',{name:'Approve',exact:true}).click();
 await page.screenshot({path:fixture.output+'/operator-review.png',fullPage:false});
 await page.keyboard.press('Tab');
 assert(await page.locator('#decision').evaluate(d=>d.contains(document.activeElement)),'dialog focus escaped');
 await page.keyboard.press('Escape');
 await page.locator('#decision').waitFor({state:'hidden'});
 await decision(card,'Approve');
 await nav('Public catalog');
 card=page.locator('#content article').filter({hasText:'portal-fixture'}); await card.waitFor();
 assert((await card.textContent()).includes(unsafe),'publisher text missing');
 assert(!(await page.evaluate(()=>window.xcastInjected)),'publisher XSS executed');
 assert(await card.locator('img').count()===0,'publisher name became markup');
 for (const [lang,width,scheme] of [['en',1440,'light'],['zh-CN',768,'dark'],['zh-TW',375,'light'],['ja',375,'dark']]) {
  await page.setViewportSize({width,height:980}); await page.emulateMedia({colorScheme:scheme});
  await page.locator('#language').selectOption(lang); await ready();
  assert(await page.locator('html').getAttribute('lang')===lang,'locale not applied');
  assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'horizontal page overflow: '+lang);
  await page.screenshot({path:fixture.output+'/'+lang+'-'+scheme+'.png',fullPage:true});
 }
 await page.locator('#language').selectOption('en'); await ready();
 await logout(); await login(false);
 await page.locator('#content article').filter({hasText:'portal-fixture'}).getByRole('button',{name:'Report issue'}).click(); await ready();
 await page.locator('#content select[name=category]').selectOption('privacy');
 await page.locator('#content textarea[name=reason]').fill('Private browser reproduction steps');
 await page.locator('#content button[type=submit]').click();
 await page.locator('#content article').filter({hasText:'Private browser reproduction steps'}).waitFor(); await ready();
 await logout(); await login(true); await nav('Reports');
 await page.setViewportSize({width:1440,height:980});
 await page.screenshot({path:fixture.output+'/operator-reports.png',fullPage:false});
 card=page.locator('#content article').filter({hasText:'Private browser reproduction steps'});
 await decision(card,'Resolve');
 await nav('Submissions');
 card=page.locator('#content article').filter({hasText:'portal-fixture'});
 await decision(card,'Disable this version');
 assert((await card.textContent()).includes('Version disabled'),'disabled state missing');
 await page.screenshot({path:fixture.output+'/safety-version-disabled.png',fullPage:true});
 await nav('Public catalog');
 assert(await page.locator('#content article').filter({hasText:'portal-fixture'}).count()===0,'disabled version still public');
 await nav('Submissions');
 card=page.locator('#content article').filter({hasText:'portal-fixture'});
 await decision(card,'Restore this version');
 await decision(card,'Suspend entire package');
 for (const lang of ['en','zh-CN','zh-TW','ja']) {
  await page.locator('#language').selectOption(lang); await ready();
  assert(await page.locator('html').getAttribute('lang')===lang,'safety locale missing');
  await page.screenshot({path:fixture.output+'/safety-package-'+lang+'.png',fullPage:true});
 }
 await page.locator('#language').selectOption('en'); await ready();
 await decision(card,'Resume entire package');
 await nav('Public catalog');
 await page.locator('#content article').filter({hasText:'portal-fixture'}).waitFor();
 await nav('Submissions');
 await decision(page.locator('#content article').filter({hasText:'portal-fixture'}),'Withdraw / take down');
 await nav('Public catalog');
 assert(await page.locator('#content article').filter({hasText:'portal-fixture'}).count()===0,'withdrawn version still public');
 await nav('Audit log');
 assert((await page.locator('#content').textContent()).includes('portal-fixture'),'audit entry missing');
 await page.screenshot({path:fixture.output+'/operator-audit.png',fullPage:false});
 assert(await page.evaluate(()=>Object.keys(localStorage).every(k=>k==='xcast-store-language') && sessionStorage.length===0),'credentials persisted in web storage');
 assert(errors.length===0,errors.join('\n'));
 await logout();
 return 'XCAST_PORTAL_ACCEPTANCE_PASSED';
}
