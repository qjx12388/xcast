import test from 'node:test';
import assert from 'node:assert/strict';
import React from './node_modules/react/index.js';
import { List, MenuBarExtra, OAuth, ViewSession, configureRuntime, handleHostResult } from './sdk.mjs';
import { OAuthService, getAccessToken, withAccessToken } from './utils.mjs';

function setup({ tokens, refresh, exchange, failure, mode = 'view' } = {}) {
  const calls = [];
  let stored = tokens;
  configureRuntime({ root: '/tmp/oauth-utils-test', manifest: { name: 'oauth-utils' }, command: { name: 'test', mode }, send(call) {
    calls.push(call);
    let value = null;
    let error;
    if (call.method === 'oauth_get_tokens') value = stored;
    if (call.method === 'oauth_set_tokens') stored = { ...call.payload.tokens, updatedAt: Date.now() };
    if (call.method === 'oauth_remove_tokens') stored = undefined;
    if (call.method === 'oauth_authorize') value = { authorizationCode: 'fixture-code' };
    if (call.method === 'oauth_exchange_code') value = exchange ?? { access_token: 'new-access', refresh_token: 'new-refresh', expires_in: 3600 };
    if (call.method === 'oauth_refresh_tokens') { value = refresh ?? { access_token: 'refreshed', expires_in: 3600 }; error = failure; }
    queueMicrotask(() => handleHostResult({ call_id: call.call_id, ok: !error, value, error }));
  } });
  const client = new OAuth.PKCEClient({ providerName: 'Fixture', providerId: 'work', redirectMethod: OAuth.RedirectMethod.App });
  const options = { client, clientId: 'owned-client', scope: ['read', 'offline'],
    authorizeUrl: 'https://provider.example/authorize', tokenUrl: 'https://provider.example/token' };
  return { client, options, calls, stored: () => stored };
}

test('OAuthService provider presets use XCast-owned identity and official endpoints', () => {
  const expected = {
    asana: ['https://app.asana.com/-/oauth_authorize', 'https://app.asana.com/-/oauth_token'],
    github: ['https://github.com/login/oauth/authorize', 'https://github.com/login/oauth/access_token'],
    google: ['https://accounts.google.com/o/oauth2/v2/auth', 'https://oauth2.googleapis.com/token'],
    jira: ['https://auth.atlassian.com/authorize', 'https://auth.atlassian.com/oauth/token'],
    linear: ['https://linear.app/oauth/authorize', 'https://api.linear.app/oauth/token'],
    slack: ['https://slack.com/oauth/v2/authorize', 'https://slack.com/api/oauth.v2.access'],
    zoom: ['https://zoom.us/oauth/authorize', 'https://zoom.us/oauth/token'],
  };
  for (const [name, [authorizeUrl, tokenUrl]] of Object.entries(expected)) {
    const service = OAuthService[name]({ clientId: `xcast-${name}`, scope: ['read', 'offline'] });
    assert.equal(service.options.clientId, `xcast-${name}`);
    assert.equal(service.options.authorizeUrl, authorizeUrl);
    assert.equal(service.options.tokenUrl, tokenUrl);
    assert.equal(service.client.providerId, name);
    assert.equal(service.client.redirectMethod, name === 'google' ? OAuth.RedirectMethod.AppURI : OAuth.RedirectMethod.Web);
    assert.equal(service.options.authorizeUrl.includes('raycast.com'), false);
    assert.equal(JSON.stringify(service.options).includes('raycast.com'), false);
  }
  assert.throws(() => OAuthService.github({ scope: 'read' }), /clientId/);
  const linear = OAuthService.linear({ clientId: 'xcast-linear' });
  assert.equal(linear.options.extraParameters.actor, 'user');
  const slack = OAuthService.slack({ clientId: 'xcast-slack', scope: ['chat:write', 'users:read'] });
  assert.equal(slack.options.scope, '');
  assert.equal(slack.options.extraParameters.user_scope, 'chat:write users:read');
  assert.deepEqual(slack.options.tokenResponseParser({
    authed_user: { access_token: 'user-token', refresh_token: 'rotate', scope: 'users:read' },
  }), { access_token: 'user-token', refresh_token: 'rotate', scope: 'users:read', expires_in: undefined });
});

async function until(predicate) {
  for (let i = 0; i < 200 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(predicate(), 'expected asynchronous authorization state');
}

test('OAuthService creates PKCE requests, saves parsed tokens and coalesces concurrent authorization', async () => {
  const fixture = setup();
  const service = new OAuthService({ ...fixture.options, extraParameters: { prompt: 'consent' } });
  const authorize = service.authorize;
  assert.deepEqual(await Promise.all([authorize(), authorize()]), ['new-access', 'new-access']);
  assert.equal(fixture.calls.filter(call => call.method === 'oauth_authorize').length, 1);
  const request = new URL(fixture.calls.find(call => call.method === 'oauth_authorize').payload.url);
  assert.equal(request.searchParams.get('scope'), 'read offline');
  assert.equal(request.searchParams.get('prompt'), 'consent');
  assert.equal(request.searchParams.get('redirect_uri'), 'xcast://oauth?package_name=oauth-utils');
  assert.equal(fixture.stored().refreshToken, 'new-refresh');
  assert.equal(await authorize(), 'new-access');
  assert.equal(fixture.calls.filter(call => call.method === 'oauth_authorize').length, 1);
});

test('OAuthService refreshes expired tokens, uses configured encoding/parser, and retains omitted refresh/id/scope', async () => {
  const fixture = setup({ tokens: { accessToken: 'old', refreshToken: 'original-refresh', idToken: 'original-id',
    scope: 'read offline', expiresIn: 0, updatedAt: 0 }, refresh: { nested: { token: 'parsed-refresh' } } });
  const service = new OAuthService({ ...fixture.options, refreshTokenUrl: 'https://provider.example/refresh', bodyEncoding: 'json',
    tokenRefreshResponseParser: value => ({ access_token: value.nested.token, expires_in: 3600 }) });
  assert.equal(await service.authorize(), 'parsed-refresh');
  const request = fixture.calls.find(call => call.method === 'oauth_refresh_tokens').payload;
  assert.deepEqual(request, { providerName: 'Fixture', providerId: 'work', endpoint: 'https://provider.example/refresh', clientId: 'owned-client',
    refreshToken: 'original-refresh', bodyEncoding: 'json', rawResponse: true });
  assert.equal(fixture.stored().refreshToken, 'original-refresh');
  assert.equal(fixture.stored().idToken, 'original-id');
  assert.equal(fixture.stored().scope, 'read offline');
  assert.ok(!fixture.calls.some(call => call.method === 'oauth_authorize'));
});

test('OAuthService keeps expired tokens without refresh tokens', async () => {
  const fixture = setup({ tokens: { accessToken: 'legacy', expiresIn: 0, updatedAt: 0 } });
  assert.equal(await new OAuthService(fixture.options).authorize(), 'legacy');
  assert.ok(!fixture.calls.some(call => call.method === 'oauth_refresh_tokens' || call.method === 'oauth_authorize'));
});

test('OAuthService persists refresh-token rotation and reauthorizes after any refresh HTTP failure', async () => {
  const expired = { accessToken: 'old', refreshToken: 'original', expiresIn: 0, updatedAt: 0 };
  let fixture = setup({ tokens: expired, refresh: { access_token: 'fresh', refresh_token: 'rotated' } });
  assert.equal(await new OAuthService(fixture.options).authorize(), 'fresh');
  assert.equal(fixture.stored().refreshToken, 'rotated');
  fixture = setup({ tokens: expired, failure: 'OAuth token endpoint returned 400 Bad Request (invalid_grant)' });
  assert.equal(await new OAuthService(fixture.options).authorize(), 'new-access');
  assert.ok(fixture.calls.some(call => call.method === 'oauth_authorize'));
  assert.ok(fixture.calls.some(call => call.method === 'oauth_remove_tokens'));
  assert.ok(fixture.calls.findIndex(call => call.method === 'oauth_remove_tokens')
    < fixture.calls.findIndex(call => call.method === 'oauth_authorize'));
  assert.match(fixture.client.description, /needs you to sign-in again/);
  fixture = setup({ tokens: expired, failure: 'OAuth token endpoint returned 503 Service Unavailable' });
  assert.equal(await new OAuthService(fixture.options).authorize(), 'new-access');
  assert.ok(fixture.calls.some(call => call.method === 'oauth_authorize'));
  assert.ok(fixture.calls.some(call => call.method === 'oauth_remove_tokens'));
  assert.equal(fixture.stored().accessToken, 'new-access');
});

test('OAuthService reauthorizes for expanded scopes and validates provider parser results before storage', async () => {
  let fixture = setup({ tokens: { accessToken: 'old', scope: 'read', updatedAt: Date.now() }, exchange: { nested: 'custom' } });
  const service = new OAuthService({ ...fixture.options, bodyEncoding: 'json', tokenResponseParser: value => ({ access_token: value.nested }) });
  assert.equal(await service.authorize(), 'custom');
  assert.equal(fixture.calls.find(call => call.method === 'oauth_exchange_code').payload.bodyEncoding, 'json');
  for (const response of [{ access_token: '' }, { access_token: 'ok', expires_in: '3600' }, { access_token: 'ok', refresh_token: {} }]) {
    fixture = setup({ exchange: response });
    await assert.rejects(new OAuthService(fixture.options).authorize(), /OAuth/);
    assert.ok(!fixture.calls.some(call => call.method === 'oauth_set_tokens'));
  }
});

test('OAuthService personal tokens avoid host/network and constructor rejects unsupported options', async () => {
  const fixture = setup();
  const service = new OAuthService({ ...fixture.options, personalAccessToken: 'personal' });
  assert.equal(await service.authorize(), 'personal');
  assert.equal(fixture.calls.length, 0);
  assert.throws(() => new OAuthService({ ...fixture.options, bodyEncoding: 'xml' }), /encoding/);
  assert.throws(() => new OAuthService({ ...fixture.options, clientId: '' }), /clientId/);
});

test('withAccessToken authorizes views before rendering, preserves props and exposes token to callbacks/helpers', async () => {
  const fixture = setup();
  const callbacks = [];
  const service = new OAuthService({ ...fixture.options, onAuthorize: params => callbacks.push(params) });
  const props = [];
  const Wrapped = withAccessToken(service)(value => {
    props.push(value);
    return React.createElement(List, null, React.createElement(List.Item, { title: getAccessToken().type }));
  });
  const session = new ViewSession(Wrapped, { input: 'unchanged' }, () => {});
  try {
    await session.start();
    await until(() => session.snapshot()?.items?.[0]?.title === 'oauth');
    assert.deepEqual(getAccessToken(), { token: 'new-access', type: 'oauth' });
    assert.deepEqual(callbacks, [{ token: 'new-access', type: 'oauth', idToken: null }]);
    assert.deepEqual(props.at(-1), { input: 'unchanged' });
  } finally { session.stop(); }
  assert.throws(getAccessToken, /Authenticate/);
});

test('withAccessToken supports personal no-view commands and suppresses authorization after command changes', async () => {
  setup({ mode: 'no-view' });
  let invoked = 0;
  let callback;
  const wrapped = withAccessToken({ authorize: () => { throw new Error('must not call'); }, personalAccessToken: 'personal',
    onAuthorize: params => { callback = params; } })(async props => {
    invoked++;
    assert.deepEqual(props, { input: 42 });
    assert.deepEqual(getAccessToken(), { token: 'personal', type: 'personal' });
  });
  await wrapped({ input: 42 });
  assert.equal(invoked, 1);
  assert.deepEqual(callback, { token: 'personal', type: 'personal' });
  configureRuntime({ root: '/tmp/other', manifest: {}, command: { name: 'other', mode: 'no-view' } });
  assert.throws(getAccessToken, /Authenticate/);
});

test('withAccessToken renders failures with Retry and suppresses late callbacks after unmount', async () => {
  setup();
  let attempts = 0;
  const Wrapped = withAccessToken({ authorize: async () => { if (!attempts++) throw new Error('provider unavailable'); return 'recovered'; } })(
    () => React.createElement(List, null, React.createElement(List.Item, { title: getAccessToken().type })));
  const session = new ViewSession(Wrapped, {}, () => {});
  try {
    await session.start();
    await until(() => session.snapshot()?.markdown?.includes('provider unavailable'));
    await session.action(session.snapshot().actions[0].id);
    await until(() => session.snapshot()?.items?.[0]?.title === 'oauth');
  } finally { session.stop(); }
  let complete;
  let callback = false;
  const Late = withAccessToken({ authorize: () => new Promise(resolve => { complete = resolve; }), onAuthorize: () => { callback = true; } })(() => null);
  const late = new ViewSession(Late, {}, () => {});
  await late.start();
  late.stop();
  complete('stale');
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.equal(callback, false);
  assert.throws(getAccessToken, /Authenticate/);
});

test('withAccessToken authenticates menu-bar commands and returns idToken in onAuthorize', async () => {
  setup({ mode: 'menu-bar' });
  let callback;
  const fixture = setup({ mode: 'menu-bar', tokens: { accessToken: 'stored', idToken: 'identity', updatedAt: Date.now() } });
  const Wrapped = withAccessToken({ client: fixture.client, authorize: async () => 'stored', onAuthorize: params => { callback = params; } })(
    () => React.createElement(MenuBarExtra, { title: `Ready ${getAccessToken().type}` }));
  const session = new ViewSession(Wrapped, {}, () => {});
  try {
    await session.start();
    await until(() => callback?.idToken === 'identity');
    await until(() => session.snapshot()?.title === 'Ready oauth');
    assert.deepEqual(callback, { token: 'stored', type: 'oauth', idToken: 'identity' });
  } finally { session.stop(); }
});

test('withAccessToken clears its token immediately when unmounted during asynchronous onAuthorize', async () => {
  setup();
  let finish;
  let started = false;
  const Wrapped = withAccessToken({ authorize: async () => 'fixture', onAuthorize: () => {
    started = true;
    return new Promise(resolve => { finish = resolve; });
  } })(() => React.createElement(List));
  const session = new ViewSession(Wrapped, {}, () => {});
  try {
    await session.start();
    await until(() => started);
    assert.equal(getAccessToken().token, 'fixture');
    session.stop();
    assert.throws(getAccessToken, /Authenticate/);
  } finally { finish?.(); session.stop(); }
});
