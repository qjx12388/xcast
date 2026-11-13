# XCast 第三方扩展生态运营

本机入口：<http://127.0.0.1:8787/store>。控制台随 `xcast-server` Docker 镜像提供，无需另起前端服务，支持跟随浏览器、英文、简体中文、繁体中文和日文。本页描述可实际使用的运营流程；开发者招募、审核值班和支持响应仍需有人负责。

## 首次启用

先按 [自托管指南](self-hosting.md) 启动本机 Compose。保留 `.env`、签名密钥和已有数据库/registry 卷。更新前以私有权限保存 `pg_dump`，另外备份签名种子和 registry 数据；数据库备份不能代替镜像备份。

为开发者和审核员使用不同账号。已有账号可直接登录；本机无邮件服务时，管理员可建立账号并设置密码：

```sh
# provision 会在终端显示一次性会话 token，请私下保存，勿写进工单或提交到仓库。
docker compose exec server xcast-server provision developer@example.com
docker compose exec server xcast-server set-password developer@example.com

docker compose exec server xcast-server provision ops@example.com
docker compose exec server xcast-server set-password ops@example.com
docker compose exec server xcast-server store-operator ops@example.com grant
```

仅对新建账号执行密码初始化；`set-password` 会撤销该账号所有已有会话。不要为现有用户重设密码作为升级步骤。已存在的专用审核账号只需 `store-operator … grant`。撤销角色用 `revoke`；授权与撤销会记入审计。没有网页提权入口，审核员不能批准或拒绝自己的提交。

密码登录会创建名为 `XCast Store Console` 的会话；点击退出会撤销它。粘贴现有 token 登录后退出只清除当前分页的凭据，不撤销被其他工具共用的 token。凭据仅在分页面内存中，语言偏好单独写入 localStorage；刷新/关闭页面会丢失内存凭据，但**不会自动撤销服务端会话**。可在原生 **Device Sessions** 中清理旧会话，现有 90 天有效期仍适用。

公开注册沿用服务器现有邮件验证配置。本机没有配置邮件时，请用管理员建立账号；控制台不能代替邮件送达和身份核验。

## 开发者接入与发布

1. 阅读 [Docker 扩展指南](docker-extensions.md)，使用独立 `@xcast/sdk`，从仓库根目录运行 `node scripts/create-extension.mjs my-tools` 生成示例。SDK 当前随仓库提供，没有独立 npm 发布包。
2. 按生成的 README 构建 Docker 镜像，在原生 **Docker Extensions** 本地安装和测试。离线本地安装无需云账号。仅声明必要的 `xcastPermissions`，验证拒绝授权时的行为。
3. 在控制台“开发者资料”填写公开名称、HTTPS 网站/支持链接。资料是自述，不代表身份认证；账号邮箱不会公开。
4. 使用 `xcast` 用户和现有会话 token 登录 OCI 网关（默认 `localhost:5002`），推送到 `publishers/<账号 UUID>/<slug>`，获取 `repository@sha256:digest`（命令见提交指南）。在“提交扩展”选择 Docker 类型，填写 slug、SemVer、最低 XCast 版本和固定 digest；也可使用 [提交脚本](extension-registry.md)。已有压缩包通道支持上传构建好的 `.tar.gz`。
5. 上传成功是“待审核”，不会立即公开。每个账号最多保留 20 个待审核版本；新版本必须高于所有历史提交，包括已拒绝/下架版本。同一类型的 slug 归首次提交账号所有；压缩包和容器使用不同 slug 空间。同一容器包的不同版本不能复用 image digest；内容未变化时无需提交新版本。
6. 在“提交版本”查看审核原因。被拒绝的版本为终态，修改后提交更高版本。开发者可撤回待审或已批准版本；撤回后需独立运营人员恢复上架。

批准后，用户可在原生 **Extension Store** 浏览并安装，无需账号。更新继续使用现有容器数据卷复制/回滚机制。浏览商店会重新获取目录；服务器不会主动推送或强制客户端更新。

## 审核与上架

审核员登录后，“提交版本”列出全站提交，可按状态筛选和分页。压缩包可通过鉴权入口下载检查；容器需按 manifest 中的不可变 digest 检查，服务器不代为拉取或执行。

批准前至少核对：

- 名称、版本、开发者资料和支持途径可理解，提交内容与说明一致。
- 固定摘要与实际检查的镜像一致；压缩包包含声明命令和所需构建文件。
- 命令能够完成主要流程；错误、取消、空结果和权限拒绝有合理反馈。
- 主机权限与用途相称；没有夹带凭据、偷偷上传用户资料或明显恶意行为。
- 知悉网络行为、依赖、许可证和已知限制；有问题则拒绝并说明需要改正的内容。

选择批准/拒绝/下架/恢复时必须填写原因或检查依据，操作进入审计。并发决策使用 revision 和数据库行锁；旧页面决策返回 409，刷新后重新评估，不能覆盖另一位审核员的处理。撤销运营角色与决策的数据库事务互相同步。

公开目录对每个 slug 选择最高 **approved** SemVer。待审新版不影响旧版。下架最高版本后会回退到仍批准的旧版。普通下架只停止该版本公开分发；安全事件应使用独立的“停用版本”或“暂停整包”。整包暂停覆盖已有和未来版本，恢复单个版本不能绕过整包暂停。

旧数据库升级时，原公开版本会保留为 approved，原因明确写为 `Previously public; migrated without human review`。这不代表补做了人工审核；管理员应自行安排复核。升级不会自动授予任何账号运营角色。

## 举报与事故处理

登录用户可从公开目录“举报问题”，选择恶意行为、隐私/权限、功能故障或滥用并填写复现信息。每人同一版本最多一条未结举报，全站个人上限为 100 条未结举报。举报详情与处理结果仅举报人和运营人员可见，扩展作者不会因此获得他人举报内容。

运营人员在“举报处理”中查看证据，选择解决或驳回并填写处理说明；处理举报**不会自动下架扩展**。确认风险后另行下架相关版本；需要阻止已安装扩展执行时，使用“停用版本”，涉及整个包时使用“暂停整包”。这些操作要求原因和最新 safety revision，写入独立安全规则与审计。运营人员可以停用自己的包，但不能自行恢复；恢复必须由另一位运营人员处理。安全恢复不改变审核状态，不会重新上架已下架版本，也不会自动重启已停止的容器。保留依据并通过既有支持渠道通知受影响用户。避免在原因、举报和审计中写密码或 token。

审计包含提交、资料修改、版本决策、举报事件、举报处理及本机授权/撤销。举报原文保留在受限举报队列，通用审计仅记录举报编号/类别及处理说明；只有运营人员可读取审计。审计在应用层只追加，数据库管理员仍能修改，不是外部不可篡改存证。

## API

除公开资料和目录外均需 `Authorization: Bearer …`。控制台鉴权响应及错误均为 `Cache-Control: no-store`。

| 方法与路径 | 用途 |
| --- | --- |
| `GET /v1/store/safety` | 公开、Ed25519 签名的安全规则与全局 revision |
| `POST /v1/store/portal/releases/{kind}/{name}/{version}/safety` | 仅运营人员，`{scope: version或package, disabled, reason, expected_revision}` |
| `GET /v1/store/publishers/{account_uuid}` | 公开显示名、HTTPS 网站/支持链接，无邮箱 |
| `GET /v1/store/portal/me` | 当前账号、角色、资料、版本计数 |
| `PUT /v1/store/portal/profile` | `{display_name, website, support_url}` |
| `GET /v1/store/portal/releases?status=pending&before=ID` | 开发者自己的版本；运营人员全站版本 |
| `POST /v1/store/portal/releases/{kind}/{name}/{version}/decision` | `{status, reason, expected_revision}` |
| `GET /v1/store/portal/releases/{kind}/{name}/{version}/archive` | 仅作者/运营人员下载待检压缩包 |
| `GET /v1/store/portal/reports?status=open&before=ID` | 举报人自己的举报；运营人员全站举报 |
| `POST /v1/store/portal/reports` | `{kind, name, version, category, reason}` |
| `POST /v1/store/portal/reports/{id}/decision` | `{status: resolved或dismissed, reason, expected_revision}` |
| `GET /v1/store/portal/audit?before=ID` | 仅运营人员，操作审计 |

`kind` 为 `extensions` 或 `containers`。版本状态为 `pending/approved/rejected/withdrawn`。列表每页最多 50 条，返回 `{items, next_cursor}`，将非空 next_cursor 作为下一页 before。提交端点和压缩包限额见 [registry 文档](extension-registry.md)。

## 分发与执行边界

普通下架停止公开目录、压缩包和 OCI 网关分发；安全停用额外限制支持此协议的已安装客户端执行。审核和签名不是代码安全认证。

- `GET /v1/store/safety` 对响应原始字节签名，包含时间、全局 revision、版本/整包规则；客户端绑定来源和公钥，持久化最高 revision/时间，拒绝回退或同 revision 篡改。响应为 `no-store`。
- 客户端最多每 60 秒刷新；GUI 每 5 秒检查容器/活动视图，归档 worker 有每秒检查。网络在线时通常一个刷新周期内停用，并非即时推送。有效离线快照最多保留 24 小时；过期暂停商店扩展，本地手动工具仍可离线无账号使用。
- 停用阻止商店扩展启动、更新、回滚和恢复，结束活动 worker 及其登记的子进程，停止托管容器并保留数据卷。恢复安全规则后仍需用户手动启动容器。已发出的 HTTP/OAuth 操作无法撤回；系统原生对话框可能仍显示，但返回后的主机操作会重新检查。
- 两个本机公开端口均经过 OCI 网关，原 registry 仅在 Docker 内网。作者可鉴权读写自己的命名空间，运营人员可鉴权读取待审镜像；匿名用户和其他账号只能获取已批准且未停用版本可达的 manifest/config/layer。已知 digest 不能绕过检查。禁止 catalog、标签枚举、跨仓库挂载及 DELETE；共享于其他公开批准镜像的层仍可公开读取。
- 已下载镜像/归档、旧客户端、宿主机用户手工运行复制的代码无法远程撤销。历史一年 immutable 缓存无法追溯清除。旧 `/xcast/...` 仓库须重新推送到作者命名空间；已知旧商店安装需重装以补齐凭据。任意外部 registry 的遗留连接可能无法识别为商店安装，需从新签名目录重装。
- 网关校验镜像可达性和摘要，不执行恶意代码扫描。Docker/Node 仍使用原有权限边界，并非完整 OS 沙箱。外网运营仍需域名、TLS、备份恢复演练、开发者联系渠道和持续人工审核；当前完成本机 Docker 闭环。

可复跑验收和具体限制见 [安全闭环证据](evidence/2026-11-11-ecosystem-safety/README.md)。此前的 [运营验收](evidence/2026-11-11-ecosystem-operations/README.md) 保留为历史记录。
