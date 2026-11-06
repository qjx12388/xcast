# Raycast OAuth 回调约定研究

更新时间：2026-11-05。本文只记录来自 Raycast 官方开发者文档、IETF 规范和 XCast 当前实现的可核对事实，供兼容实现使用。

## 官方契约

Raycast 将扩展视为 public native client，只支持 OAuth 2.0 Authorization Code + PKCE。官方示例要求扩展先用 `OAuth.PKCEClient.authorizationRequest()` 生成 `state`、`codeVerifier`、S256 `codeChallenge` 和 `redirectURI`，再调用 `authorize()`，最后将 `authorizationCode`、`clientId`、`codeVerifier`、`redirect_uri` 和 `grant_type=authorization_code` 发送到 token endpoint。官方说明不应在扩展中保存 client secret。[Raycast OAuth](https://developers.raycast.com/api-reference/oauth.md#prerequisites)、[RFC 7636](https://datatracker.ietf.org/doc/html/rfc7636)

`OAuth.RedirectMethod` 的公开值和注册回调如下：

| 值 | 官方回调/含义 |
| --- | --- |
| `Web` | `https://raycast.com/redirect?packageName=Extension`；不接受 query 的提供商可注册 `https://raycast.com/redirect/extension`，并在授权请求的 `extraParameters.redirect_uri` 中指定该无参数 URL。 |
| `App` | `raycast://oauth?package_name=Extension`。 |
| `AppURI` | `com.raycast:/oauth?package_name=Extension`，注意是单斜杠。 |
| `ClientIdMetadataDocument` | 使用 `https://www.raycast.com/.well-known/oauth-client-metadata/raycast.json` 作为缺省 `client_id`；前提是提供商支持 OAuth Client ID Metadata Documents。 |

来源：[OAuth.RedirectMethod](https://developers.raycast.com/api-reference/oauth.md#oauthredirectmethod)、[OAuth authorization](https://developers.raycast.com/api-reference/oauth.md#authorizing)。`packageName=Extension` 是示例占位符，实际扩展应使用自己的包名。

Raycast 的 OAuth overlay 负责在浏览器打开授权页面，并在提供商重定向后重新打开扩展；开发模式下官方特别警告不要在授权期间热重载，否则重新初始化 PKCE client 会造成 state mismatch。[OAuth Flow](https://developers.raycast.com/api-reference/oauth.md#oauth-flow)

`OAuthService` 是 `@raycast/utils` 的高阶封装：接收一个 `OAuth.PKCEClient`、`clientId`、`scope`、`authorizeUrl` 和 `tokenUrl`，其内置服务还可能配置 refresh/revocation URL、body encoding、响应解析器和稳定的 `providerId` token namespace。它不是新的回调协议，最终仍使用 `PKCEClient`。[OAuthService](https://developers.raycast.com/utilities/oauth/oauthservice.md)

刷新错误的官方一手实现也已核对：`@raycast/utils@2.3.3` 的 npm 发布包
[`dist/main.js`](https://unpkg.com/@raycast/utils@2.3.3/dist/main.js) 中，
`OAuthService.authorize()` 在过期令牌刷新返回空结果后重新调用授权；
`refreshTokens()` 对任何非成功 HTTP 响应都会更新“需要重新登录”的 client
描述、调用 `client.removeTokens()` 并返回空结果（约 4415、4481--4508 行），
而不是只处理 `invalid_grant`/`invalid_token`。因此 503 等临时 HTTP 错误也会清除
旧会话并进入重新授权；刷新响应解析异常仍直接抛出。

## XCast 当前行为

XCast 按官方公开 API 的 PKCE 约定实现，使用自己的应用身份。用户已明确选择“使用官方的方式，而不照搬官方的 OAuth 登录”。当前 [SDK](../extensions/bridge/sdk.mjs) 与 [宿主回调模块](../crates/xcast-desktop/src/oauth.rs) 对应如下：

| 方法 | XCast 行为 |
| --- | --- |
| `App` | `xcast://oauth?package_name=<manifest.name>` |
| `AppURI` | `dev.xcast.xcast:/oauth?package_name=<manifest.name>` |
| `Web` | 使用显式配置的 `XCAST_OAUTH_WEB_REDIRECT` 或 `extraParameters.redirect_uri`，必须是 HTTPS；支持无查询参数 URL。未配置则明确报错。 |
| `ClientIdMetadataDocument` | 回调为 `dev.xcast.xcast:/oauth`，client ID 必须是显式 HTTPS metadata URL 或 `XCAST_OAUTH_CLIENT_METADATA_URL`。没有默认公共托管文档。 |
| `Loopback` | XCast 特有方法，固定 `http://127.0.0.1:18443/callback`，只在该方法授权期间监听。 |

开发 app bundle 已声明两个自有 URL scheme。原生 URL 事件由宿主按随机 state 路由到尚在运行的扩展会话；错误路由、重复参数、错误包名、重放和已结束会话的回调均被拒绝。授权 URL 中 client ID、redirect URI、state 和 S256 challenge 必须与生成请求一致。手工修改授权 URL 时也不能覆盖这些绑定。

Token exchange 由宿主执行，`PKCEClient.exchangeCode()` 是 XCast 补充接口。它使用原始 verifier、获准 code 和精确 redirect URI，不给扩展进程增加网络权限。公网 endpoint 使用 HTTPS；HTTP 只允许 localhost/127.0.0.1。Token 存放于 macOS Keychain，按扩展目录及 `providerId`（缺省 providerName）隔离；保存的 client ID 和 revocation endpoint 在新 worker 刷新 token 时保留。退出先移除本地 token，再异步发送带 client ID 的 revocation，请求不跟随重定向并在 10 秒超时。

## 外部配置与剩余工作

提供商须注册 XCast 的 client ID 和精确回调 URI；只允许 Raycast 官方 URI 的既有 OAuth 应用不能直接复用。XCast 不接管 `raycast://`、`com.raycast:`，也不使用官方 relay 或 metadata document 作为自己的应用身份。配置步骤与使用示例见 [XCast OAuth](oauth.md)。

通用 `OAuthService` 已实现令牌复用、自动 refresh、可选刷新 URL、JSON/表单编码及自定义 token/refresh 响应解析。`withAccessToken` 在 view/no-view/menu-bar 命令授权成功后执行原命令，并触发 `onAuthorize`；`getAccessToken` 提供命令范围的同步令牌读取。官方契约：[OAuthService](https://developers.raycast.com/utilities/oauth/oauthservice.md)、[withAccessToken](https://developers.raycast.com/utilities/oauth/withaccesstoken.md)、[getAccessToken](https://developers.raycast.com/utilities/oauth/getaccesstoken.md)。自动刷新保留提供商省略的 refresh token；任意 refresh HTTP 错误都会清除旧凭证并重新授权，解析器异常则直接报错。宿主代发请求，不放开扩展进程网络；详见 [权限边界](oauth.md#高阶-oauth-工具)。

Web relay 与 CIMD 使用方必须部署自己的 HTTPS 服务/文档；当前仓库没有已部署的公共服务。Web 回调可由自有 relay 把 code/state 转发至 `xcast://oauth`，仍由一次性 state 校验原始会话。CIMD 还需要 provider 支持并实际获取该文档。内置提供商预设、透明拦截扩展自身的网络客户端和设置界面统一注销仍是后续兼容项；高阶 helper 不得绕过宿主权限边界。

## 验收要求

自动化覆盖授权 URL 参数（`response_type=code`、S256 challenge、state、client ID、精确 redirect URI）、错误 callback/state、重放、code exchange 绑定、providerId 和 token storage/revoke。`scripts/acceptance/oauth.py` 使用本地测试 provider、真实 Keychain 和隔离 macOS 窗口，Web relay 与 CIMD 身份均为模拟；验收结果以 [兼容记录](compatibility.md) 为准。第三方真实登录需要提供商的有效 XCast OAuth 注册；本地测试不能证明浏览器 consent、公共 HTTPS relay、CIMD 文档发现或真实提供商兼容。

