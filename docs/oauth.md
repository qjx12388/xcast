# XCast 扩展 OAuth

XCast 使用 Authorization Code + PKCE（S256），遵循 Raycast 的公开
`OAuth.PKCEClient` 调用约定，使用 XCast 自己的应用身份。无需 XCast 账号。
不要把 client secret 放入扩展；已有的 Raycast 专用 OAuth 注册须由提供商
另行添加 XCast 回调或创建 public native client。

## 原生应用配置

1. 运行 `bash scripts/bundle-macos.sh`，启动生成的
   `target/debug/bundle/XCast.app`。该 bundle 声明 `xcast` 和
   `dev.xcast.xcast` URL scheme；分发签名、公证另行配置。
2. 在提供商后台创建支持 PKCE S256 的 public native client，取得 client ID。
3. 使用扩展 `package.json` 中的 `name` 注册精确回调：

| SDK 方法 | 注册 URI（以 `my-extension` 为例） |
| --- | --- |
| `OAuth.RedirectMethod.App` | `xcast://oauth?package_name=my-extension` |
| `OAuth.RedirectMethod.AppURI` | `dev.xcast.xcast:/oauth?package_name=my-extension` |
| `OAuth.RedirectMethod.Loopback`（XCast 补充） | `http://127.0.0.1:18443/callback` |

扩展保持运行直到回调完成；授权中不要热重载或结束会话。宿主等待最多
120 秒，结束扩展会话会取消等待。多个本地副本会争用 URL scheme，验收时
仅保留目标 app 实例。Loopback 仅在授权期间监听，端口占用会明确报错。

```js
import { OAuth } from "@raycast/api";

const client = new OAuth.PKCEClient({
  providerName: "My Provider",
  providerId: "my-provider-account",
  redirectMethod: OAuth.RedirectMethod.AppURI,
  revocationEndpoint: "https://provider.example/oauth/revoke",
});

export async function signIn() {
  const request = await client.authorizationRequest({
    endpoint: "https://provider.example/oauth/authorize",
    clientId: "YOUR_PUBLIC_CLIENT_ID",
    scope: "read",
  });
  const { authorizationCode } = await client.authorize(request);
  const tokens = await client.exchangeCode({
    endpoint: "https://provider.example/oauth/token",
    authorizationCode,
  });
  await client.setTokens(tokens);
  return client.getTokens();
}
```

`exchangeCode()` 是 XCast 补充接口：宿主发送 token 请求，绑定原始 verifier、
client ID、code 和 redirect URI。不可信 Node 扩展仍不能直接访问网络或
任意启动进程；已有扩展自行调用 `fetch`、axios 等的 token 交换代码需要适配。
公网 OAuth endpoint 要求 HTTPS，HTTP 仅允许 localhost/127.0.0.1 测试。
`getTokens()` 返回的 `isExpired()` 可检查过期；直接使用 PKCEClient 时由调用方
处理刷新，下面的 `OAuthService` 会自动复用和刷新令牌。

Token 保存在 macOS Keychain，按扩展目录和 `providerId` 隔离，未提供
providerId 时使用 providerName。重启可恢复；迁移扩展目录会改变 namespace。
`removeTokens()` 先清除本地记录，再异步尽力撤销远端 token，优先 refresh token。
撤销失败不会恢复本地登录态。

## 高阶 OAuth 工具

`@raycast/utils` 已提供通用 `OAuthService`、`withAccessToken` 和
`getAccessToken`，遵循官方公开调用方式：

```js
import { OAuthService, withAccessToken, getAccessToken } from "@raycast/utils";

const service = new OAuthService({
  client, // 上例中的 XCast PKCEClient
  clientId: "YOUR_PUBLIC_CLIENT_ID",
  scope: ["read", "offline_access"],
  authorizeUrl: "https://provider.example/oauth/authorize",
  tokenUrl: "https://provider.example/oauth/token",
  onAuthorize: ({ type }) => console.log("Authenticated", type),
});

function Command(props) {
  const { token, type } = getAccessToken();
  // 在经过宿主许可的 API 中使用 token，不要输出或展示 token。
  return renderCommand(props, type);
}
export default withAccessToken(service)(Command);
```

`authorize()` 返回 access token，同一 service 的并发调用共享请求。已有未过期
且 scope 足够的令牌直接复用；过期时向 `refreshTokenUrl`（默认 `tokenUrl`）
发送 refresh grant。提供商未重新返回 refresh token、id token 或 scope 时保留
旧值，返回新值时保存轮换结果。任意 refresh HTTP 错误都会清除旧凭证并重新
授权（包括 503）；刷新响应解析异常则直接报错。该行为与
`@raycast/utils@2.3.3` 的官方实现一致。

支持 `bodyEncoding: "json" | "url-encoded"`、`extraParameters`、
`tokenResponseParser`、`tokenRefreshResponseParser` 和 `personalAccessToken`。
解析器接收已解码 JSON，返回 OAuth token response。宿主请求超时 30 秒、不跟随
重定向，请求和响应分别限制为 32 KiB / 64 KiB；提供商错误仅暴露状态和受限错误码。
`refreshTokens()` 与可配置编码/原始响应的 `exchangeCode()` 是 XCast 的宿主传输
补充接口，并非 Raycast PKCEClient 的官方方法。

`withAccessToken(service)` 适用于 view、no-view 和 menu-bar 命令，授权成功后
执行原命令，保留原 props。`onAuthorize` 由 wrapper 调用，直接调用
`service.authorize()` 不触发该回调。`getAccessToken()` 同步返回 `{ token, type }`
（`oauth` 或 `personal`），未授权或切换命令后会报错。视图授权失败显示 Retry；
菜单栏提供重试菜单项。卸载后忽略尚未完成的授权结果，但不取消宿主 HTTP 请求。

当前未提供 `OAuthService.github/google/asana/jira/linear/slack/zoom` 预设，
也不使用 Raycast 的默认客户端或代理。扩展可显式配置自己的 public client 和
通用 service。不可信 worker 仍受 Seatbelt 网络限制和 Node 权限限制；OAuth
网络请求由宿主执行。宿主校验 URL、参数和大小，但未按 manifest 声明限制
提供商域名，也未在宿主单独证明 worker 提交的 code/refresh token 归属；不能
将此边界描述为完整的网络权限隔离。

## 自有 HTTPS relay 与 CIMD

以下配置必须传给 **XCast 桌面进程**，仓库 `.env` 不会自动加载到桌面进程：

```sh
XCAST_OAUTH_WEB_REDIRECT='https://auth.your-domain.example/redirect' \
XCAST_OAUTH_CLIENT_METADATA_URL='https://auth.your-domain.example/client.json' \
target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop
```

- `Web`：部署自有 HTTPS relay，注册其精确 URI。扩展也可在
  `extraParameters.redirect_uri` 指定 HTTPS URI，兼容提供商要求的无查询参数
  URL。relay 把提供商返回的 code/state 或 error/state 转发至
  `xcast://oauth`；不要在日志中记录 code。宿主用一次性随机 state 路由到原会话。
- `ClientIdMetadataDocument`：提供商必须支持并能获取自有 HTTPS client
  metadata 文档。文档应声明 public client、PKCE 和
  `dev.xcast.xcast:/oauth` 回调；client ID 为文档 HTTPS URL，可用上述环境
  变量或 `authorizationRequest({ clientId: ... })` 设置。

未配置 Web relay 或 CIMD 文档时明确报错，没有已部署的 XCast 公共服务默认值。
XCast 不使用 Raycast 的登录页、relay、metadata 文档或凭证，也不接管其 scheme。

## 本地验收

构建后运行 `python3 scripts/acceptance/oauth.py`。脚本使用独立数据目录、
本地 PKCE provider、真实 Keychain、PID 定向 URL 事件及窗口截图文字核对；
需要已解锁的 macOS 桌面和已有的屏幕捕捉、辅助功能授权。锁屏时脚本会提前
停止，防止把被冻结的窗口截图误判为产品状态。结束时清除本次 Keychain 记录、停止测试
进程并恢复输入法，截图与日志留在输出的临时目录。

测试关闭真实浏览器 consent；Web relay 与 CIMD URL 为模拟配置。通过本地测试
不能证明真实提供商登录、公共 relay 部署或 metadata 文档发现成功。
当前结果和其余兼容缺口见 [兼容清单](compatibility.md) 与
[OAuth 契约研究](raycast-oauth-research.md)。

高阶工具另运行 `python3 scripts/acceptance/oauth-service.py`，覆盖真实窗口中的
表单/JSON 编码、响应解析器、wrapper 回调、Keychain 重启恢复、连续刷新和
服务器失败后的 Retry。它同样需要解锁桌面，并只访问本地模拟提供商。
