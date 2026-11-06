import React from './node_modules/react/index.js';
import { Action, ActionPanel, Detail, List, MenuBarExtra, OAuth, environment } from './sdk.mjs';

function tokenValue(value) {
  if (typeof value !== 'string' || !value || value.length > 16_384) throw new TypeError('OAuth response requires a valid access token');
  return value;
}

function parsedTokens(response, parser) {
  const result = parser ? parser(response) : response;
  if (!result || typeof result !== 'object' || Array.isArray(result)) throw new TypeError('OAuth token parser must return a token response');
  const tokens = {
    accessToken: tokenValue(result.accessToken ?? result.access_token),
    refreshToken: result.refreshToken ?? result.refresh_token,
    idToken: result.idToken ?? result.id_token,
    expiresIn: result.expiresIn ?? result.expires_in,
    scope: Array.isArray(result.scope) ? result.scope.join(' ') : result.scope,
  };
  for (const field of ['refreshToken', 'idToken', 'scope']) {
    if (tokens[field] !== undefined && (typeof tokens[field] !== 'string' || tokens[field].length > 16_384)) {
      throw new TypeError(`OAuth ${field} must be a string`);
    }
  }
  if (tokens.expiresIn !== undefined && (!Number.isFinite(tokens.expiresIn) || tokens.expiresIn < 0)) {
    throw new TypeError('OAuth expiresIn must be a non-negative number');
  }
  return tokens;
}

export class OAuthService {
  constructor(options) {
    if (!(options?.client instanceof OAuth.PKCEClient)) throw new TypeError('OAuthService requires an OAuth.PKCEClient');
    if (typeof options.clientId !== 'string' || !options.clientId) throw new TypeError('OAuthService requires an XCast-registered clientId');
    const scope = Array.isArray(options.scope) ? options.scope.join(' ') : options.scope;
    if (typeof scope !== 'string') throw new TypeError('OAuthService scope must be a string or string array');
    if (!['json', 'url-encoded'].includes(options.bodyEncoding ?? 'url-encoded')) throw new TypeError('unsupported OAuth body encoding');
    for (const name of ['authorizeUrl', 'tokenUrl']) {
      if (typeof options[name] !== 'string' || !options[name]) throw new TypeError(`OAuthService requires ${name}`);
    }
    this.options = { ...options, scope };
    this.client = options.client;
    this.personalAccessToken = options.personalAccessToken;
    this.onAuthorize = options.onAuthorize;
    // Keep this method callable when the instance is passed to withAccessToken.
    this.authorize = this.authorize.bind(this);
  }

  // Provider presets intentionally use the provider's public endpoints.  They
  // never contain Raycast client ids or relay URLs: callers must register an
  // XCast client and provide its id (and configure the XCast-owned HTTPS
  // redirect for Web providers).
  static _preset(name, options, defaults) {
    if (!options || typeof options !== 'object') throw new TypeError(`OAuthService.${name} requires options`);
    if (typeof options.clientId !== 'string' || !options.clientId) {
      throw new TypeError(`OAuthService.${name} requires an XCast-registered clientId`);
    }
    const redirectMethod = defaults.redirectMethod ?? OAuth.RedirectMethod.Web;
    const client = new OAuth.PKCEClient({
      redirectMethod,
      providerName: options.providerName ?? defaults.providerName,
      providerId: options.providerId ?? name,
      description: options.description ?? `Connect your ${defaults.providerName} account`,
    });
    const extraParameters = { ...(defaults.extraParameters ?? {}), ...(options.extraParameters ?? {}) };
    return new OAuthService({ ...options, client, clientId: options.clientId,
      authorizeUrl: options.authorizeUrl ?? defaults.authorizeUrl,
      tokenUrl: options.tokenUrl ?? defaults.tokenUrl,
      refreshTokenUrl: options.refreshTokenUrl ?? defaults.refreshTokenUrl,
      scope: options.scope ?? defaults.scope ?? '',
      ...(Object.keys(extraParameters).length ? { extraParameters } : {}),
      ...(options.bodyEncoding ? { bodyEncoding: options.bodyEncoding } : defaults.bodyEncoding ? { bodyEncoding: defaults.bodyEncoding } : {}),
      ...(defaults.tokenResponseParser && !options.tokenResponseParser ? { tokenResponseParser: defaults.tokenResponseParser } : {}),
    });
  }

  static asana(options) { return OAuthService._preset('asana', options, {
    providerName: 'Asana', authorizeUrl: 'https://app.asana.com/-/oauth_authorize',
    tokenUrl: 'https://app.asana.com/-/oauth_token', refreshTokenUrl: 'https://app.asana.com/-/oauth_token',
  }); }

  static github(options) { return OAuthService._preset('github', options, {
    providerName: 'GitHub', authorizeUrl: 'https://github.com/login/oauth/authorize',
    tokenUrl: 'https://github.com/login/oauth/access_token', refreshTokenUrl: 'https://github.com/login/oauth/access_token',
    bodyEncoding: 'url-encoded',
  }); }

  static google(options) { return OAuthService._preset('google', options, {
    providerName: 'Google', redirectMethod: OAuth.RedirectMethod.AppURI,
    authorizeUrl: 'https://accounts.google.com/o/oauth2/v2/auth', tokenUrl: 'https://oauth2.googleapis.com/token',
    refreshTokenUrl: 'https://oauth2.googleapis.com/token', bodyEncoding: 'url-encoded',
  }); }

  static jira(options) { return OAuthService._preset('jira', options, {
    providerName: 'Jira', authorizeUrl: 'https://auth.atlassian.com/authorize',
    tokenUrl: 'https://auth.atlassian.com/oauth/token', refreshTokenUrl: 'https://auth.atlassian.com/oauth/token',
  }); }

  static linear(options) { return OAuthService._preset('linear', options, {
    providerName: 'Linear', authorizeUrl: 'https://linear.app/oauth/authorize',
    tokenUrl: 'https://api.linear.app/oauth/token', refreshTokenUrl: 'https://api.linear.app/oauth/token',
    extraParameters: { actor: 'user' },
  }); }

  static slack(options) {
    if (!options || typeof options !== 'object') throw new TypeError('OAuthService.slack requires options');
    // Slack's OAuth v2 endpoint distinguishes bot scopes (`scope`) from
    // user-token scopes (`user_scope`). Raycast's preset exposes the latter
    // through the service scope option, so keep the base OAuth scope empty
    // and forward the requested scopes explicitly.
    const requestedScope = Array.isArray(options.scope) ? options.scope.join(' ') : (options.scope ?? '');
    return OAuthService._preset('slack', {
      ...options,
      scope: '',
      extraParameters: { user_scope: requestedScope, ...(options.extraParameters ?? {}) },
    }, {
      providerName: 'Slack', authorizeUrl: 'https://slack.com/oauth/v2/authorize',
      tokenUrl: 'https://slack.com/api/oauth.v2.access', refreshTokenUrl: 'https://slack.com/api/oauth.v2.access',
      bodyEncoding: 'url-encoded',
      tokenResponseParser: response => ({
        access_token: response?.authed_user?.access_token ?? response?.access_token,
        scope: response?.authed_user?.scope ?? response?.scope,
        refresh_token: response?.authed_user?.refresh_token ?? response?.refresh_token,
        expires_in: response?.authed_user?.expires_in ?? response?.expires_in,
      }),
    });
  }

  static zoom(options) { return OAuthService._preset('zoom', options, {
    providerName: 'Zoom', authorizeUrl: 'https://zoom.us/oauth/authorize',
    tokenUrl: 'https://zoom.us/oauth/token', refreshTokenUrl: 'https://zoom.us/oauth/token',
    bodyEncoding: 'url-encoded',
  }); }

  authorize() {
    if (!this.pending) {
      this.pending = this.authorizeOnce().finally(() => { this.pending = undefined; });
    }
    return this.pending;
  }

  async authorizeOnce() {
    const options = this.options;
    if (this.personalAccessToken) return tokenValue(this.personalAccessToken);
    const previous = await this.client.getTokens();
    const requested = options.scope.split(/\s+/).filter(Boolean);
    const granted = previous?.scope?.split(/\s+/);
    const scopeMatches = !granted || requested.every(scope => granted.includes(scope));
    if (previous && scopeMatches) {
      // Raycast keeps a token without a refresh token usable even when its
      // expiresIn window has elapsed; only a refreshable expired token enters
      // the refresh flow.
      if (!previous.isExpired() || !previous.refreshToken) return tokenValue(previous.accessToken);
      let response;
      try {
        response = await this.client.refreshTokens({
          endpoint: options.refreshTokenUrl ?? options.tokenUrl,
          clientId: options.clientId, refreshToken: previous.refreshToken,
          bodyEncoding: options.bodyEncoding, rawResponse: true,
        });
      } catch (error) {
        // Raycast OAuthService treats every failed refresh HTTP response as
        // a lost session: remove the local credentials and re-authorize. This
        // includes temporary provider statuses such as 503; retry is offered
        // by the authorization UI rather than retaining a known-failed grant.
        this.client.description = `${this.client.providerName} needs you to sign-in again. Press ↵ or click the button below to continue.`;
        await this.client.removeTokens();
      }
      if (response !== undefined) {
        const tokens = parsedTokens(response, options.tokenRefreshResponseParser);
        // Providers may omit these on refresh; retain them unless rotated.
        for (const field of ['refreshToken', 'idToken', 'scope']) tokens[field] ??= previous[field];
        await this.client.setTokens(tokens);
        return tokens.accessToken;
      }
    }
    const request = await this.client.authorizationRequest({
      endpoint: options.authorizeUrl, clientId: options.clientId,
      scope: options.scope, extraParameters: options.extraParameters,
    });
    const { authorizationCode } = await this.client.authorize(request);
    const response = await this.client.exchangeCode({ endpoint: options.tokenUrl,
      authorizationCode, bodyEncoding: options.bodyEncoding, rawResponse: true });
    const tokens = parsedTokens(response, options.tokenResponseParser);
    await this.client.setTokens(tokens);
    return tokens.accessToken;
  }
}

// One worker serves an extension. Include the command identity so a token from
// a previous invocation is not exposed to another command before its own auth.
let access;
function commandIdentity() { return `${environment.supportPath}\0${environment.commandName}`; }
export function getAccessToken() {
  if (!access || access.command !== commandIdentity()) throw new Error('Authenticate with withAccessToken before calling getAccessToken');
  return { token: access.token, type: access.type };
}

export function withAccessToken(options) {
  if (typeof options?.authorize !== 'function') throw new TypeError('withAccessToken requires authorize');
  return Component => {
    if (typeof Component !== 'function') throw new TypeError('withAccessToken requires a component or function');
    async function authenticate(active = () => true, publish = () => {}) {
      const command = commandIdentity();
      access = undefined;
      const personal = Boolean(options.personalAccessToken);
      const token = tokenValue(personal ? options.personalAccessToken : await options.authorize());
      const params = { token, type: personal ? 'personal' : 'oauth' };
      if (options.client) params.idToken = personal ? null : (await options.client.getTokens())?.idToken ?? null;
      // Ignore completions belonging to a command which is no longer active.
      if (!active() || command !== commandIdentity()) return undefined;
      const authorized = { command, ...params };
      access = authorized;
      publish(authorized);
      try { await options.onAuthorize?.(params); }
      catch (error) { if (access === authorized) access = undefined; throw error; }
      if (!active() || command !== commandIdentity()) {
        if (access === authorized) access = undefined;
        return undefined;
      }
      return authorized;
    }

    function AuthorizedView(props) {
      const [state, setState] = React.useState({});
      const [retry, setRetry] = React.useState(0);
      React.useEffect(() => {
        let active = true;
        setState({});
        // Delay auth until after mounting, and do not publish late results from
        // an unmounted view (including its onAuthorize callback).
        let published;
        const run = async () => {
          const authorized = await authenticate(() => active, value => { published = value; });
          if (active && authorized) setState({ authorized });
        };
        run().catch(error => { if (active) setState({ error }); });
        return () => { active = false; if (published && access === published) access = undefined; };
      }, [retry]);
      if (state.authorized) return React.createElement(Component, props);
      const attempt = () => setRetry(value => value + 1);
      if (environment.commandMode === 'menu-bar') {
        return React.createElement(MenuBarExtra, { title: state.error ? 'Authorization failed' : 'Authorizing…', isLoading: !state.error },
          state.error && React.createElement(MenuBarExtra.Item, { title: 'Retry Authorization', onAction: attempt }));
      }
      if (state.error) return React.createElement(Detail, { markdown: `# Authorization failed\n\n${state.error.message}`,
        actions: React.createElement(ActionPanel, null, React.createElement(Action, { title: 'Retry Authorization', onAction: attempt })) });
      return React.createElement(List, { isLoading: true });
    }

    function WithAccessToken(props) {
      if (environment.commandMode === 'no-view') return authenticate().then(value => value && Component(props));
      return React.createElement(AuthorizedView, props);
    }
    WithAccessToken.displayName = `withAccessToken(${Component.displayName ?? Component.name ?? 'Command'})`;
    return WithAccessToken;
  };
}
