import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { OAuth, configureRuntime, handleHostResult } from './sdk.mjs';

function client(redirectMethod = OAuth.RedirectMethod.App) {
  return new OAuth.PKCEClient({ providerName: 'Example', redirectMethod });
}
const options = { endpoint: 'https://provider.example/authorize', clientId: 'xcast-client', scope: 'read offline' };
function mockHost({ deferAuthorize = false } = {}) {
  const calls = [];
  configureRuntime({ send(message) {
    calls.push(message);
    const value = message.method === 'oauth_prepare_loopback' ? { redirectURI: message.payload.redirectURI ?? 'http://127.0.0.1:34567/callback' } : message.method === 'oauth_authorize' ? { authorizationCode: 'one-time-code' } : { access_token: 'test-token' };
    if (!deferAuthorize || message.method !== 'oauth_authorize') {
      queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value }));
    }
  } });
  return calls;
}

test('native OAuth follows PKCE with XCast-owned App and AppURI callback identities', async () => {
  mockHost();
  for (const [method, uri] of [[OAuth.RedirectMethod.App, 'xcast://oauth?package_name=Extension'],
    [OAuth.RedirectMethod.AppURI, 'dev.xcast.xcast:/oauth?package_name=Extension'],
    [OAuth.RedirectMethod.Loopback, 'http://127.0.0.1:34567/callback']]) {
    const request = await client(method).authorizationRequest(options);
    assert.equal(request.redirectURI, uri);
    assert.match(request.codeVerifier, /^[A-Za-z0-9_-]{43}$/);
    assert.equal(request.codeChallenge, createHash('sha256').update(request.codeVerifier).digest('base64url'));
    const url = new URL(request.toURL());
    for (const [key, value] of Object.entries({ response_type: 'code', client_id: 'xcast-client',
      redirect_uri: uri, state: request.state, code_challenge: request.codeChallenge, code_challenge_method: 'S256', scope: 'read offline' })) {
      assert.deepEqual(url.searchParams.getAll(key), [value]);
    }
    assert.notEqual((await client(method).authorizationRequest(options)).state, request.state);
  }
});

test('loopback reservation supplies the same redirect to authorization and token exchange', async () => {
  for (const redirect of [undefined, 'http://127.0.0.1:23145/callback']) {
    const calls = mockHost();
    const instance = client(OAuth.RedirectMethod.Loopback);
    const request = await instance.authorizationRequest({ ...options,
      ...(redirect ? { extraParameters: { redirect_uri: redirect } } : {}) });
    const uri = redirect ?? 'http://127.0.0.1:34567/callback';
    assert.equal(calls[0].method, 'oauth_prepare_loopback');
    assert.equal(calls[0].payload.redirectURI, redirect);
    assert.equal(new URL(request.toURL()).searchParams.get('redirect_uri'), uri);
    await instance.authorize(request);
    await instance.exchangeCode({ endpoint: 'https://provider.example/token', authorizationCode: 'one-time-code' });
    assert.deepEqual(calls.map(call => call.method), ['oauth_prepare_loopback', 'oauth_authorize', 'oauth_exchange_code']);
    assert.equal(calls[1].payload.loopbackPrepared, true);
    assert.equal(calls[1].payload.redirectURI, uri);
    assert.equal(calls[2].payload.redirectURI, uri);
  }
});

test('occupied fixed loopback port fails before opening authorization', async () => {
  const calls = [];
  configureRuntime({ send(message) {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: false, error: 'OAuth callback port unavailable' }));
  } });
  await assert.rejects(client(OAuth.RedirectMethod.Loopback).authorizationRequest({ ...options,
    extraParameters: { redirect_uri: 'http://127.0.0.1:23145/callback' } }), /port unavailable/);
  assert.deepEqual(calls.map(call => call.method), ['oauth_prepare_loopback']);
});

test('Web requires an owned HTTPS relay and supports the documented redirect_uri override', async () => {
  const previous = process.env.XCAST_OAUTH_WEB_REDIRECT;
  try {
    delete process.env.XCAST_OAUTH_WEB_REDIRECT;
    await assert.rejects(client(OAuth.RedirectMethod.Web).authorizationRequest(options), /XCast-owned HTTPS relay/);
    process.env.XCAST_OAUTH_WEB_REDIRECT = 'https://auth.xcast.example/redirect?packageName=Extension';
    const web = client(OAuth.RedirectMethod.Web);
    assert.equal((await web.authorizationRequest(options)).redirectURI, process.env.XCAST_OAUTH_WEB_REDIRECT);
    const request = await web.authorizationRequest({ ...options,
      extraParameters: { redirect_uri: 'https://auth.xcast.example/redirect/extension', access_type: 'offline' } });
    assert.equal(request.redirectURI, 'https://auth.xcast.example/redirect/extension');
    assert.equal(new URL(request.toURL()).searchParams.get('access_type'), 'offline');
    const calls = mockHost();
    await web.authorize({ url: `${request.toURL()}&prompt=consent` });
    await web.exchangeCode({ endpoint: 'https://provider.example/token', authorizationCode: 'one-time-code' });
    assert.equal(calls[0].payload.redirectURI, request.redirectURI);
    assert.equal(calls[1].payload.redirectURI, request.redirectURI);
    assert.equal(calls[1].payload.codeVerifier, request.codeVerifier);
  } finally {
    if (previous === undefined) delete process.env.XCAST_OAUTH_WEB_REDIRECT;
    else process.env.XCAST_OAUTH_WEB_REDIRECT = previous;
  }
});

test('CIMD requires an owned metadata URL and accepts an explicit client ID', async () => {
  const previous = process.env.XCAST_OAUTH_CLIENT_METADATA_URL;
  const cimd = client(OAuth.RedirectMethod.ClientIdMetadataDocument);
  try {
    delete process.env.XCAST_OAUTH_CLIENT_METADATA_URL;
    for (const value of [undefined, '', '   ']) {
      if (value === undefined) delete process.env.XCAST_OAUTH_CLIENT_METADATA_URL;
      else process.env.XCAST_OAUTH_CLIENT_METADATA_URL = value;
      assert.equal(OAuth.clientIdMetadataDocument, undefined);
      await assert.rejects(cimd.authorizationRequest({ endpoint: options.endpoint, scope: 'read' }), /CIMD needs XCAST_OAUTH_CLIENT_METADATA_URL/);
      const explicit = await cimd.authorizationRequest({ ...options, clientId: 'https://other.xcast.example/client.json' });
      assert.equal(explicit.clientId, 'https://other.xcast.example/client.json');
    }
    process.env.XCAST_OAUTH_CLIENT_METADATA_URL = 'https://auth.xcast.example/client.json';
    assert.equal(OAuth.clientIdMetadataDocument, process.env.XCAST_OAUTH_CLIENT_METADATA_URL);
    const request = await cimd.authorizationRequest({ endpoint: options.endpoint, scope: 'read' });
    assert.equal(request.clientId, process.env.XCAST_OAUTH_CLIENT_METADATA_URL);
    assert.equal(request.redirectURI, 'dev.xcast.xcast:/oauth');
    const explicit = await cimd.authorizationRequest({ ...options, clientId: 'https://other.xcast.example/client.json' });
    assert.equal(explicit.clientId, 'https://other.xcast.example/client.json');
    await assert.rejects(cimd.authorizationRequest(options), /Invalid URL/);
  } finally {
    if (previous === undefined) delete process.env.XCAST_OAUTH_CLIENT_METADATA_URL;
    else process.env.XCAST_OAUTH_CLIENT_METADATA_URL = previous;
  }
});

test('custom authorize URLs preserve state, client ID, redirect and S256 binding without duplicate parameters', async () => {
  const app = client();
  const request = await app.authorizationRequest(options);
  const calls = mockHost({ deferAuthorize: true });
  for (const key of ['state', 'client_id', 'redirect_uri', 'response_type', 'code_challenge', 'code_challenge_method']) {
    const altered = new URL(request.toURL());
    altered.searchParams.set(key, 'changed');
    await assert.rejects(app.authorize({ url: altered.toString() }), /mismatch/);
    await assert.rejects(app.authorize({ url: `${request.toURL()}&${key}=duplicate` }), /mismatch/);
  }
  assert.equal(calls.length, 0);
  const pending = app.authorize(request);
  await assert.rejects(app.authorize(request), /already in progress/);
  await assert.rejects(app.authorizationRequest(options), /already in progress/);
  handleHostResult({ call_id: calls[0].call_id, ok: true, value: { authorizationCode: 'one-time-code' } });
  await pending;
  await assert.rejects(app.exchangeCode({ endpoint: options.endpoint, authorizationCode: 'wrong-code' }), /matching request/);
  await app.authorizationRequest(options);
  await assert.rejects(app.authorize(request), /mismatch/);
  await assert.rejects(app.exchangeCode({ endpoint: options.endpoint, authorizationCode: 'one-time-code' }), /matching request/);
});

test('OAuth rejects unsafe endpoints, callback identities and PKCE overrides', async () => {
  assert.throws(() => client('invalid'), /unsupported/);
  for (const endpoint of ['http://public.example/auth', 'https://user:pass@provider.example/auth', 'https://provider.example/auth#secret']) {
    await assert.rejects(client().authorizationRequest({ ...options, endpoint }), /without credentials or fragment/);
  }
  for (const uri of ['raycast://oauth?package_name=Extension', 'com.raycast:/oauth', 'file:///oauth', 'xcast://other', 'xcast://oauth:123', 'xcast://oauth#secret']) {
    await assert.rejects(client().authorizationRequest({ ...options, extraParameters: { redirect_uri: uri } }), /supported callback scheme/);
  }
  for (const key of ['state', 'client_id', 'response_type', 'code_challenge', 'code_challenge_method']) {
    await assert.rejects(client().authorizationRequest({ ...options, extraParameters: { [key]: 'override' } }), /cannot be overridden/);
  }
  await assert.rejects(client().authorizationRequest({ ...options, extraParameters: { prompt: true } }), /must be strings/);
  for (const uri of ['http://localhost:123/callback', 'http://127.0.0.1:18443/other', 'xcast://oauth?state=static',
    'xcast://oauth?code=static', 'xcast://oauth?error=static', 'xcast://oauth?package_name=a&package_name=b']) {
    await assert.rejects(client().authorizationRequest({ ...options, extraParameters: { redirect_uri: uri } }), /redirect/);
  }
});

test('OAuth callbacks identify the invoking extension and providerId namespaces stored tokens', async () => {
  const calls = mockHost();
  configureRuntime({ manifest: { name: 'my-provider-extension' }, send(message) {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  try {
    for (const method of [OAuth.RedirectMethod.App, OAuth.RedirectMethod.AppURI]) {
      const request = await client(method).authorizationRequest(options);
      assert.equal(new URL(request.redirectURI).searchParams.get('package_name'), 'my-provider-extension');
    }
    const instance = new OAuth.PKCEClient({ providerName: 'Example', providerId: 'work', redirectMethod: OAuth.RedirectMethod.App });
    await instance.setTokens({ access_token: 'test-token' });
    assert.equal(await instance.getTokens(), undefined);
    await instance.removeTokens();
    assert.deepEqual(calls.map(call => [call.method, call.payload.providerId]), [
      ['oauth_set_tokens', 'work'], ['oauth_get_tokens', 'work'], ['oauth_remove_tokens', 'work']]);
  } finally { mockHost(); }
});

 test('provider identity accompanies Docker-capable host calls', async () => {
  const calls = mockHost();
  const pkce = new OAuth.PKCEClient({providerName:'Fixture', providerId:'work', redirectMethod:OAuth.RedirectMethod.Loopback});
  const request = await pkce.authorizationRequest(options);
  await pkce.authorize(request);
  for (const call of calls.filter(call => call.method.startsWith('oauth_'))) {
    assert.equal(call.payload.providerName, 'Fixture');
    assert.equal(call.payload.providerId, 'work');
  }
});

test('HostClient keeps bearer tokens out of its bridge contract', async () => {
  const calls = [];
  configureRuntime({ send(message) {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id:message.call_id,ok:true,value:message.method === 'oauth_request' ? {status:200,body:'{"name":"fixture"}'} : {connected:true} }));
  } });
  const instance = new OAuth.HostClient({providerId:'fixture'});
  assert.deepEqual(await instance.connect(), {connected:true});
  assert.deepEqual(await instance.status(), {connected:true});
  assert.equal((await instance.request({url:'https://example.com/v1/me'})).status,200);
  await instance.disconnect();
  assert.deepEqual(calls.map(c=>c.method),['oauth_connect','oauth_status','oauth_request','oauth_remove_tokens']);
  assert.deepEqual(calls[2].payload,{providerId:'fixture',url:'https://example.com/v1/me',method:'GET'});
  assert.equal(instance.getTokens,undefined);
  await assert.rejects(instance.request({url:12}),/URL/);
  assert.throws(()=>new OAuth.HostClient({providerId:''}),/provider/);
});
