# 本机 Docker 生态运营与 npm SDK

服务均由本机 Compose 承载，不进行公网部署或公共 npm 发布。保留已有数据库、注册表卷、账号和签名密钥。运营控制台地址由实际端口映射决定；本次为 `http://127.0.0.1:5002/store`。

```sh
python3 scripts/local-operations.py setup
python3 scripts/local-operations.py status
python3 scripts/local-operations.py rehearse
```

`setup` 可重复执行：创建独立开发者、审核员、用户，以及演示团队、已批准与待审核版本。`rehearse` 每次使用新版本，完成发布、批准、举报、下架、恢复、安全停用、恢复、举报结案。账号密码仅保存在权限为 0600 的 `secrets/local-operations.json`；控制台可用这些账号手工演练。不要提交或分享该文件。脚本登录得到的临时 token 在结束时撤销。

下架影响新安装；安全停用影响受管理的安装与运行。已知 digest、匿名仓库与手工运行的镜像仍受已有 OCI 部署边界限制，不能把下架称为远程撤回。具体见 [生态安全说明](ecosystem-operations.md)。

## 独立 SDK 与本地 npm

`extensions/sdk` 是独立 npm 包 `@xcast/sdk@0.1.0`。预打包复制 bridge 的依赖闭包，包内不依赖仓库相对路径；应用/容器初始化宿主协议后才提供受授权的能力。现有不声明 SDK 依赖的扩展继续使用 bundled SDK。独立包与运行时统一 React 实例，支持 hooks。

```sh
# 启动本机 Verdaccio，打包/发布/外部目录安装/类型检查/容器验证
python3 scripts/local-npm.py
# 为新扩展锁定独立 SDK 并生成 package-lock.json
node scripts/create-extension.mjs my-tools --registry http://127.0.0.1:4873
```

Verdaccio 位于 Compose `ecosystem` profile，默认仅监听 `127.0.0.1:4873`，持久卷 `npm_data`。`@xcast/*` 仅来自此本机仓库，不回源公网；其他依赖可以代理 npmjs。发布需登录，匿名可读取。凭据在 `secrets/local-npm.json`（0600）。验证脚本拒绝用不同内容覆盖同一版本；有代码变化时先升级版本，再发布。不要删除卷来绕过版本一致性。

Docker 构建需要从 BuildKit 连接回环仓库；本机 OrbStack 已验证：

```sh
docker build --network=host -f extensions/runtime/Dockerfile \
  --build-arg XCAST_EXTENSION=my-tools \
  --build-arg npm_config_registry=http://127.0.0.1:4873 \
  --build-arg npm_config_replace_registry_host=always \
  -t my-tools:local .
```

最终验收容器以 `--network=none` 运行 SDK 渲染。构建时获取 npm 依赖仍需要本地缓存或 npm 代理连接；不是全流程离线安装保证。其他 Docker 环境需支持 host networking。

主入口包含常用 UI、宿主操作类型；`@xcast/sdk/utils` 有运行时导出，当前尚未提供 TypeScript 声明，SDK 也不代表覆盖所有 Raycast API。扩展仍需声明 `xcastPermissions` 并通过宿主授权；容器内文件系统和网络能力不等于完整 OS 沙箱。详见 [SDK 文档](../extensions/sdk/README.md) 和 [兼容性](compatibility.md)。

AI 使用宿主上的私有配置，见 [AI 配置与边界](local-ai.md)，无需把 API key 放入运营服务或扩展容器。
