'use strict';
// Tokens are intentionally kept out of localStorage, URLs, and cookies.
let token = '', minted = false, me = null, view = 'catalog', generation = 0, decision = null;
let before = null, filter = '', reportTarget = null;
const $ = id => document.getElementById(id);
const translations = {
 en: {
  ecosystem:'Extensions',workspace:'EXTENSION WORKSPACE',language:'Language',system:'System',catalog:'Public catalog',releases:'Submissions',publish:'Submit extension',reports:'Reports',profile:'Developer profile',audit:'Audit log',signIn:'Sign in',signOut:'Sign out',refresh:'Refresh',cancel:'Cancel',confirm:'Confirm',email:'Email',password:'Password',token:'Session token',useToken:'Or use a session token',register:'Create account',registered:'Check your email to verify your account, then sign in.',sessionNote:"Credentials stay in this tab’s memory. Use a dedicated session token.",onboarding:'Local accounts can be provisioned by the operator. Self-registration requires email delivery configured on the server.',boundary:'Review is a distribution decision, not a security guarantee. Extensions remain untrusted.',reason:'Reason / review evidence',reviewNote:'Inspect the package or pinned image before approving. State changes require a reason and are audited.',developer:'DEVELOPER',operator:'OPERATIONS',empty:'No matching records.',loginRequired:'Sign in to manage submissions and reports.',loading:'Loading…',saved:'Saved.',submitted:'Submitted for review. The version is not publicly available until approved.',pending:'Pending review',approved:'Approved',rejected:'Rejected',withdrawn:'Withdrawn',open:'Open',resolved:'Resolved',dismissed:'Dismissed',all:'All states',status:'Status',more:'Older records',newest:'Newest records',approve:'Approve',reject:'Reject',withdraw:'Withdraw / take down',restore:'Restore',resolve:'Resolve',dismiss:'Dismiss',manifest:'Package manifest',preview:'Download for inspection',publisher:'Publisher',account:'Account ID',kind:'Package type',extensions:'Archive extension',containers:'Docker extension',name:'Package name',version:'Version',minimum:'Minimum XCast version',image:'Immutable image reference',archive:'Built .tar.gz archive',submit:'Submit for review',submitNote:'Use the independent XCast SDK. Upload a built archive, or push a container image and submit its immutable repository@sha256:digest. New versions must be newer than every previous submission. Maximum 20 pending versions per developer.',profileNote:'Your display name and HTTPS links are public. They do not represent identity verification. Account email stays private.',displayName:'Display name',website:'Website (HTTPS, optional)',support:'Support URL (HTTPS, optional)',save:'Save profile',report:'Report issue',category:'Category',malware:'Malware / suspicious behavior',privacy:'Privacy / permissions',broken:'Broken functionality',abuse:'Abuse / policy violation',details:'Issue details',sendReport:'Send report',reportNote:'Reports are private to you and operators. Include reproduction steps; do not include passwords or tokens.',resolution:'Resolution',updated:'Updated',auditNote:'Append-only application audit. Local server administrators can still alter the database.',actor:'Actor',action:'Action',localCLI:'Local server CLI',error:'Request failed',stale:'This record changed. Refresh before trying again.',notAllowed:'Permission denied. Refresh to check your current role.',authError:'Session expired or invalid. Sign in again.',networkError:'Cannot reach the server. Your action was not confirmed.',packageLimit:'The compressed archive must be at most 64 MiB.',downloaded:'Archive downloaded for inspection; do not execute untrusted code on the host.',notPublic:'This version is not in the public catalog.',publishedBy:'Published by',skip:'Skip to content'
 },
 'zh-CN': {
  ecosystem:'扩展生态',workspace:'扩展工作台',language:'语言',system:'跟随系统',catalog:'公开目录',releases:'版本提交',publish:'提交扩展',reports:'举报处理',profile:'开发者资料',audit:'操作审计',signIn:'登录',signOut:'退出登录',refresh:'刷新',cancel:'取消',confirm:'确认',email:'邮箱',password:'密码',token:'会话令牌',useToken:'或使用会话令牌',register:'创建账号',registered:'请通过邮件验证账号，然后登录。',sessionNote:'凭据仅保存在当前标签页内存中，请使用专用会话令牌。',onboarding:'本地账号可由运营人员创建。开放注册需先配置服务端邮件发送。',boundary:'审核决定是否分发，不构成安全保证。扩展仍应视为不可信程序。',reason:'原因 / 审核依据',reviewNote:'批准前请检查扩展包或固定摘要的镜像。状态变更必须填写原因，并会记录审计。',developer:'开发者工作台',operator:'运营工作台',empty:'暂无匹配记录。',loginRequired:'登录后管理提交与举报。',loading:'加载中…',saved:'已保存。',submitted:'已提交审核，批准前此版本不会公开分发。',pending:'待审核',approved:'已批准',rejected:'已拒绝',withdrawn:'已下架',open:'待处理',resolved:'已解决',dismissed:'已驳回',all:'所有状态',status:'状态',more:'较早记录',newest:'最新记录',approve:'批准',reject:'拒绝',withdraw:'撤回 / 下架',restore:'恢复上架',resolve:'解决',dismiss:'驳回',manifest:'扩展清单',preview:'下载检查包',publisher:'发布者',account:'账号 ID',kind:'扩展类型',extensions:'压缩包扩展',containers:'Docker 扩展',name:'扩展标识',version:'版本',minimum:'最低 XCast 版本',image:'不可变镜像地址',archive:'已构建的 .tar.gz 扩展包',submit:'提交审核',submitNote:'使用独立的 XCast SDK。上传构建后的扩展包，或先推送容器镜像，再提交 repository@sha256:digest。新版本必须高于所有历史提交，每位开发者最多保留 20 个待审版本。',profileNote:'显示名称和 HTTPS 链接会公开展示，不代表身份认证；账号邮箱保持私密。',displayName:'显示名称',website:'网站（HTTPS，可选）',support:'支持链接（HTTPS，可选）',save:'保存资料',report:'举报问题',category:'问题类别',malware:'恶意软件 / 可疑行为',privacy:'隐私 / 权限',broken:'功能故障',abuse:'滥用 / 违规',details:'问题详情',sendReport:'提交举报',reportNote:'举报仅你与运营人员可见。请提供复现步骤，不要包含密码或令牌。',resolution:'处理结果',updated:'更新时间',auditNote:'应用仅追加审计记录；拥有本地服务器权限的管理员仍能修改数据库。',actor:'操作人',action:'操作',localCLI:'本机服务器命令',error:'请求失败',stale:'记录已发生变化，请刷新后重试。',notAllowed:'权限不足，请刷新确认当前角色。',authError:'会话已过期或无效，请重新登录。',networkError:'无法连接服务器，操作结果尚未确认。',packageLimit:'压缩包不得超过 64 MiB。',downloaded:'检查包已下载，请勿直接在宿主机执行不可信代码。',notPublic:'此版本不在公开目录中。',publishedBy:'发布者',skip:'跳到主要内容'
 },
 'zh-TW': {
  ecosystem:'擴充生態',workspace:'擴充工作台',language:'語言',system:'跟隨系統',catalog:'公開目錄',releases:'版本提交',publish:'提交擴充',reports:'檢舉處理',profile:'開發者資料',audit:'操作稽核',signIn:'登入',signOut:'登出',refresh:'重新整理',cancel:'取消',confirm:'確認',email:'電子郵件',password:'密碼',token:'工作階段權杖',useToken:'或使用工作階段權杖',register:'建立帳號',registered:'請透過郵件驗證帳號，然後登入。',sessionNote:'憑證僅儲存在目前分頁的記憶體中，請使用專用工作階段權杖。',onboarding:'本機帳號可由營運人員建立。開放註冊需先設定伺服器郵件發送。',boundary:'審核決定是否分發，不構成安全保證。擴充仍應視為不可信程式。',reason:'原因 / 審核依據',reviewNote:'批准前請檢查擴充套件或固定摘要的映像檔。狀態變更必須填寫原因，並會記錄稽核。',developer:'開發者工作台',operator:'營運工作台',empty:'暫無符合的紀錄。',loginRequired:'登入後管理提交與檢舉。',loading:'載入中…',saved:'已儲存。',submitted:'已提交審核，批准前此版本不會公開分發。',pending:'待審核',approved:'已批准',rejected:'已拒絕',withdrawn:'已下架',open:'待處理',resolved:'已解決',dismissed:'已駁回',all:'所有狀態',status:'狀態',more:'較早紀錄',newest:'最新紀錄',approve:'批准',reject:'拒絕',withdraw:'撤回 / 下架',restore:'恢復上架',resolve:'解決',dismiss:'駁回',manifest:'擴充清單',preview:'下載檢查套件',publisher:'發佈者',account:'帳號 ID',kind:'擴充類型',extensions:'壓縮套件擴充',containers:'Docker 擴充',name:'擴充識別碼',version:'版本',minimum:'最低 XCast 版本',image:'不可變映像檔位址',archive:'已建置的 .tar.gz 擴充套件',submit:'提交審核',submitNote:'使用獨立的 XCast SDK。上傳建置後的套件，或先推送容器映像檔，再提交 repository@sha256:digest。新版本必須高於所有歷史提交，每位開發者最多保留 20 個待審版本。',profileNote:'顯示名稱和 HTTPS 連結會公開展示，不代表身分驗證；帳號電子郵件保持私密。',displayName:'顯示名稱',website:'網站（HTTPS，選填）',support:'支援連結（HTTPS，選填）',save:'儲存資料',report:'檢舉問題',category:'問題類別',malware:'惡意軟體 / 可疑行為',privacy:'隱私 / 權限',broken:'功能故障',abuse:'濫用 / 違規',details:'問題詳情',sendReport:'提交檢舉',reportNote:'檢舉僅你與營運人員可見。請提供重現步驟，不要包含密碼或權杖。',resolution:'處理結果',updated:'更新時間',auditNote:'應用程式僅追加稽核紀錄；擁有本機伺服器權限的管理員仍能修改資料庫。',actor:'操作人',action:'操作',localCLI:'本機伺服器命令',error:'請求失敗',stale:'紀錄已發生變化，請重新整理後重試。',notAllowed:'權限不足，請重新整理確認目前角色。',authError:'工作階段已過期或無效，請重新登入。',networkError:'無法連線至伺服器，操作結果尚未確認。',packageLimit:'壓縮套件不得超過 64 MiB。',downloaded:'檢查套件已下載，請勿直接在主機執行不可信程式碼。',notPublic:'此版本不在公開目錄中。',publishedBy:'發佈者',skip:'跳至主要內容'
 },
 ja: {
  ecosystem:'拡張機能',workspace:'拡張機能ワークスペース',language:'言語',system:'システムに従う',catalog:'公開カタログ',releases:'提出バージョン',publish:'拡張機能を提出',reports:'通報',profile:'開発者プロフィール',audit:'監査ログ',signIn:'ログイン',signOut:'ログアウト',refresh:'更新',cancel:'キャンセル',confirm:'確認',email:'メールアドレス',password:'パスワード',token:'セッショントークン',useToken:'セッショントークンを使う',register:'アカウント作成',registered:'メールでアカウントを確認してからログインしてください。',sessionNote:'認証情報はこのタブのメモリ内だけに保持されます。専用のセッショントークンを使用してください。',onboarding:'ローカルアカウントは運営者が作成できます。公開登録にはサーバーのメール送信設定が必要です。',boundary:'審査は配布の判断であり、安全性の保証ではありません。拡張機能は信頼できないプログラムとして扱われます。',reason:'理由 / 審査の根拠',reviewNote:'承認前にパッケージまたはダイジェスト固定のイメージを検査してください。変更には理由が必要で、監査ログに記録されます。',developer:'開発者ワークスペース',operator:'運営ワークスペース',empty:'該当する記録はありません。',loginRequired:'提出と通報を管理するにはログインしてください。',loading:'読み込み中…',saved:'保存しました。',submitted:'審査に提出しました。承認されるまで公開配布されません。',pending:'審査待ち',approved:'承認済み',rejected:'却下',withdrawn:'公開停止',open:'未対応',resolved:'解決済み',dismissed:'棄却',all:'すべての状態',status:'状態',more:'以前の記録',newest:'最新の記録',approve:'承認',reject:'却下',withdraw:'撤回 / 公開停止',restore:'公開を再開',resolve:'解決',dismiss:'棄却',manifest:'パッケージ情報',preview:'検査用にダウンロード',publisher:'公開者',account:'アカウント ID',kind:'パッケージ形式',extensions:'アーカイブ拡張機能',containers:'Docker 拡張機能',name:'パッケージ名',version:'バージョン',minimum:'最低 XCast バージョン',image:'不変のイメージ参照',archive:'ビルド済み .tar.gz ファイル',submit:'審査に提出',submitNote:'独立した XCast SDK を使用してください。ビルド済みアーカイブ、またはプッシュ済みの repository@sha256:digest を提出します。新バージョンは過去のすべての提出より新しくする必要があります。開発者ごとに審査待ちは最大20件です。',profileNote:'表示名と HTTPS リンクは公開されますが、本人確認を意味しません。メールアドレスは非公開です。',displayName:'表示名',website:'ウェブサイト（HTTPS、任意）',support:'サポート URL（HTTPS、任意）',save:'プロフィールを保存',report:'問題を通報',category:'分類',malware:'マルウェア / 不審な動作',privacy:'プライバシー / 権限',broken:'機能の不具合',abuse:'不正利用 / 規約違反',details:'問題の詳細',sendReport:'通報する',reportNote:'通報は本人と運営者だけが閲覧できます。再現手順を記入し、パスワードやトークンを含めないでください。',resolution:'対応結果',updated:'更新日時',auditNote:'アプリは監査ログを追記します。ローカルサーバー管理者はデータベースを変更できます。',actor:'操作者',action:'操作',localCLI:'ローカルサーバー CLI',error:'リクエストに失敗しました',stale:'記録が変更されました。更新して再試行してください。',notAllowed:'権限がありません。更新して現在の権限を確認してください。',authError:'セッションが無効または期限切れです。再度ログインしてください。',networkError:'サーバーに接続できません。操作結果は未確認です。',packageLimit:'圧縮ファイルは64 MiB以下にしてください。',downloaded:'検査用ファイルをダウンロードしました。信頼できないコードをホストで実行しないでください。',notPublic:'このバージョンは公開カタログにありません。',publishedBy:'公開者',skip:'メインコンテンツへ'
 }
};
for (const [lang, words] of Object.entries({
 en:['Website','Support','Reported','Profile updated','Operator granted','Operator revoked','Report resolved','Report dismissed'],
 'zh-CN':['网站','支持','已举报','已更新资料','已授予运营权限','已撤销运营权限','已解决举报','已驳回举报'],
 'zh-TW':['網站','支援','已檢舉','已更新資料','已授予營運權限','已撤銷營運權限','已解決檢舉','已駁回檢舉'],
 ja:['ウェブサイト','サポート','通報済み','プロフィール更新','運営権限を付与','運営権限を取り消し','通報解決','通報棄却']
})) ['websiteLink','supportLink','reported','profile-updated','operator-granted','operator-revoked','report-resolved','report-dismissed'].forEach((key,i)=>translations[lang][key]=words[i]);
for (const [lang, words] of Object.entries({
 en:['Disable this version','Restore this version','Suspend entire package','Resume entire package','Version disabled','Package suspended','This safety action blocks execution in updated XCast clients and public downloads. Package suspension covers all versions, including future submissions. The reason is public.','Version restored','Package resumed'],
 'zh-CN':['安全禁用此版本','解除此版本禁用','暂停整个扩展包','解除整包暂停','此版本已安全禁用','整个扩展包已暂停','此安全操作会阻止新版 XCast 客户端运行与公开下载。整包暂停覆盖全部版本及未来提交，原因将公开。','版本禁用已解除','整包暂停已解除'],
 'zh-TW':['安全停用此版本','解除此版本停用','暫停整個擴充套件','解除整包暫停','此版本已安全停用','整個擴充套件已暫停','此安全操作會阻止新版 XCast 用戶端執行與公開下載。整包暫停涵蓋全部版本及未來提交，原因將公開。','版本停用已解除','整包暫停已解除'],
 ja:['このバージョンを安全停止','このバージョンの停止を解除','全バージョンを停止','パッケージの停止を解除','バージョン安全停止中','全バージョン停止中','更新済みXCastでの実行と公開ダウンロードを制限します。パッケージの停止は今後の提出を含む全バージョンに適用されます。理由は公開されます。','バージョン停止解除','パッケージ停止解除']
})) ['disableVersion','restoreVersion','suspendPackage','resumePackage','versionDisabled','packageSuspended','safetyNote','safety-restored','package-resumed'].forEach((key,i)=>translations[lang][key]=words[i]);
for (const lang of Object.keys(translations)) {
 translations[lang]['safety-disabled']=translations[lang].versionDisabled;
 translations[lang]['package-suspended']=translations[lang].packageSuspended;
}
for (const [lang, words] of Object.entries({
 en:['Enterprise Admin','Team','No teams found.','Organization SSO','Protocol','Entity ID','SSO URL','Enforced','Default Role','SAML SP Entity ID','SAML ACS URL','SAML Signing Cert PEM','Save SSO','Load SAML SP Metadata','Copy XML','Verified Domains','Domain','Capture Mode','Claim Domain','Verify','Verified','Pending','SCIM 2.0 Tokens','Token Label','Create SCIM Token','Copy token once (hidden after leaving):','Revoke','Revoked','Active','Enterprise Policy','Require SSO','Require 2FA','Require E2EE','Cloud Sync','AI Allowed','Block Unlisted Extensions','Audit Retention Days','Max Stale Hours','IP Allowlist CIDRs','Allowed Extensions','Allowed AI Models','Blocked Websites','Save Policy','Security Audit Log','Prune Expired Audit Logs','Pruned','Import SAML IdP Metadata XML','SAML IdP Metadata XML','Paste Okta, Entra ID, or generic SAML 2.0 EntityDescriptor XML to auto-configure IdP Entity ID, SSO URL, and signing certificate.','Or load .xml file','Paste or load SAML IdP Metadata XML first.','SAML IdP Metadata XML must be at most 256 KiB.','SAML IdP metadata imported.'],
 'zh-CN':['企业管理','团队','暂无团队。','组织单点登录 (SSO)','协议','实体 ID (Entity ID)','SSO 地址','强制 SSO','默认角色','SAML SP Entity ID','SAML ACS 地址','SAML 签名证书 PEM','保存 SSO 配置','加载 SAML SP 元数据','复制 XML','已验证域名','域名','捕获模式','声明域名','验证','已验证','待验证','SCIM 2.0 令牌','令牌标签','创建 SCIM 令牌','请立即复制此一次性令牌（离开后不再显示）：','吊销','已吊销','有效','企业策略','强制 SSO','强制 2FA','强制端到端加密','云同步','允许 AI','拦截未列出的扩展','审计保留天数','策略最大过期小时数','IP 白名单 CIDR','允许的扩展列表','允许的 AI 模型','屏蔽网站域名','保存策略','安全审计日志','清理过期审计日志','已清理','导入 SAML IdP 元数据 XML','SAML IdP 元数据 XML','粘贴 Okta、Entra ID 或通用 SAML 2.0 EntityDescriptor XML，自动配置 IdP 实体 ID、SSO 地址与签名证书。','或选择 .xml 文件','请先粘贴或选择 SAML IdP 元数据 XML。','SAML IdP 元数据 XML 不能超过 256 KiB。','SAML IdP 元数据已导入。'],
 'zh-TW':['企業管理','團隊','暫無團隊。','組織單一登入 (SSO)','協定','實體 ID (Entity ID)','SSO 位址','強制 SSO','預設角色','SAML SP Entity ID','SAML ACS 位址','SAML 簽章憑證 PEM','儲存 SSO 設定','載入 SAML SP 中繼資料','複製 XML','已驗證網域','網域','擷取模式','宣告網域','驗證','已驗證','待驗證','SCIM 2.0 權杖','權杖標籤','建立 SCIM 權杖','請立即複製此一次性權杖（離開後不再顯示）：','撤銷','已撤銷','啟用中','企業政策','強制 SSO','強制 2FA','強制端到端加密','雲端同步','允許 AI','封鎖未列出擴充','稽核保留天數','政策最大過期時數','IP 允許清單 CIDR','允許的擴充清單','允許的 AI 模型','封鎖網站網域','儲存政策','安全稽核日誌','清理過期稽核日誌','已清理','匯入 SAML IdP 中繼資料 XML','SAML IdP 中繼資料 XML','貼上 Okta、Entra ID 或通用 SAML 2.0 EntityDescriptor XML，自動設定 IdP 實體 ID、SSO 位址與簽章憑證。','或選擇 .xml 檔案','請先貼上或選擇 SAML IdP 中繼資料 XML。','SAML IdP 中繼資料 XML 不可超過 256 KiB。','SAML IdP 中繼資料已匯入。'],
 ja:['エンタープライズ管理','チーム','チームが見つかりません。','組織 SSO','プロトコル','エンティティ ID','SSO URL','SSO を強制','既定ロール','SAML SP Entity ID','SAML ACS URL','SAML 署名証明書 PEM','SSO を保存','SAML SP メタデータ読込','XML をコピー','検証済みドメイン','ドメイン','キャプチャモード','ドメインを追加','検証','検証済み','未検証','SCIM 2.0 トークン','トークンラベル','SCIM トークン作成','一度限りのトークンを今すぐコピーしてください：','失効','失効済み','有効','エンタープライズポリシー','SSO 必須','2FA 必須','E2EE 必須','クラウド同期','AI を許可','未許可拡張をブロック','監査保持日数','最大キャッシュ期限 (時間)','IP 許可リスト (CIDR)','許可拡張機能','許可 AI モデル','ブロック対象サイト','ポリシーを保存','セキュリティ監査ログ','期限切れ監査ログを削除','削除済み','SAML IdP メタデータ XML をインポート','SAML IdP メタデータ XML','Okta、Entra ID、または標準的な SAML 2.0 EntityDescriptor XML を貼り付けて、IdP エンティティ ID・SSO URL・署名証明書を自動設定します。','または .xml ファイルを選択','先に SAML IdP メタデータ XML を貼り付けるか選択してください。','SAML IdP メタデータ XML は 256 KiB 以下にしてください。','SAML IdP メタデータをインポートしました。']
})) ['enterprise','team','noTeams','entSso','protocol','entityId','ssoUrl','enforced','defaultRole','samlSpEntity','samlAcs','samlCertPem','saveSso','loadSamlMeta','copyXml','domains','domain','captureMode','claimDomain','verifyDomain','verified','pendingVerify','scimTokens','tokenLabel','createToken','tokenOnceNote','revoke','revoked','active','entPolicy','requireSso','require2fa','requireE2ee','cloudSync','aiAllowed','blockUnlisted','retentionDays','maxStaleHours','ipAllowlist','allowedExts','allowedModels','blockedWebsites','savePolicy','entAudit','pruneAudit','prunedCount','importIdpMeta','idpMetaXml','idpMetaNote','idpMetaFile','idpMetaRequired','idpMetaLimit','idpMetaImported'].forEach((key,i)=>translations[lang][key]=words[i]);
let choice = 'system';
try { choice = localStorage.getItem('xcast-store-language') || 'system'; } catch {}
function locale() {
 const raw = choice === 'system' ? navigator.language : choice;
 if (/^zh-(TW|HK|Hant)/i.test(raw)) return 'zh-TW';
 if (/^zh/i.test(raw)) return 'zh-CN';
 return /^ja/i.test(raw) ? 'ja' : 'en';
}
const t = key => translations[locale()][key] || translations.en[key] || key;
function el(tag, attrs = {}, ...children) {
 const node = document.createElement(tag);
 for (const [key, value] of Object.entries(attrs)) {
  if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
  else if (value !== false && value != null) node.setAttribute(key, value === true ? '' : value);
 }
 for (const child of children.flat(Infinity)) if (child != null && child !== false) node.append(child instanceof Node ? child : document.createTextNode(String(child)));
 return node;
}
const button = (text, fn, cls = '') => el('button', {type:'button',class:cls,onclick:fn}, text);
const label = (key, input) => el('label', {}, el('span', {}, t(key)), input);
function notice(message = '', bad = false) { $('notice').textContent = message; $('notice').className = bad ? 'error' : ''; }
async function api(path, {method = 'GET', data, raw = false, text = false, headers = {}} = {}) {
 let response;
 try {
  response = await fetch(path, {method, cache:'no-store', credentials:'omit', redirect:'error', headers:{...(token ? {Authorization:`Bearer ${token}`} : {}), ...(data && !(data instanceof File) ? {'Content-Type':'application/json'} : {}), ...headers}, body:data instanceof File ? data : data === undefined ? undefined : JSON.stringify(data)});
 } catch { throw new Error(t('networkError')); }
 if (!response.ok) {
  let detail = '';
  try { detail = (await response.json()).error || ''; } catch {}
  const known = {401:'authError',403:'notAllowed',409:'stale'};
  const error = new Error(`${known[response.status] ? t(known[response.status]) : t('error')} (${response.status})${detail ? ': '+detail : ''}`);
  error.status = response.status;
  throw error;
 }
 return raw ? response.blob() : text ? response.text() : response.status === 204 ? null : response.json();
}
function translateShell() {
 document.documentElement.lang = locale();
 document.title = `XCast · ${t('ecosystem')}`;
 document.querySelectorAll('[data-i18n]').forEach(node => node.textContent = t(node.dataset.i18n));
 document.querySelector('.skip').textContent = t('skip');
 $('language').options[0].textContent = t('system');
 $('session').textContent = t(token ? 'signOut' : 'signIn');
 $('refresh').textContent = t('refresh');
 $('nav').setAttribute('aria-label', t('workspace'));
 $('nav').replaceChildren(...['catalog','releases','publish','reports','profile',...(me ? ['enterprise'] : []),...(me?.is_operator ? ['audit'] : [])].map(key => el('button',{type:'button','aria-current':view===key ? 'page' : false,onclick:()=>navigate(key)},t(key))));
 $('context').textContent = t(me?.is_operator ? 'operator' : 'developer');
 $('title').textContent = t(view);
}
function navigate(next) {
 if (next !== view) { before = null; filter = ''; }
 view = next; notice(); load();
}
function badge(status) { return el('span',{class:`badge ${status}`},t(status)); }
function time(value) { return el('time',{datetime:value},new Date(value).toLocaleString(locale())); }
function fields(entries) { return el('div',{class:'form-grid'},...entries.map(([key,input])=>label(key,input))); }
function formSubmit(form, fn) {
 form.addEventListener('submit', async event => {
  event.preventDefault(); const submit = form.querySelector('[type=submit]'); submit.disabled = true;
  try { await fn(new FormData(form)); } catch (e) { notice(e.message,true); }
  finally { submit.disabled = false; }
 });
}
async function catalog(root) {
 const data = await api('/v1/store/index');
 const packages = [...data.packages.map(p=>({...p,kind:'extensions'})),...(data.containers || []).map(p=>({...p,kind:'containers'}))];
 if (!packages.length) { root.append(el('div',{class:'empty'},t('empty'))); return; }
 const grid = el('div',{class:'grid'}); root.append(grid);
 const profiles = new Map();
 await Promise.all([...new Set(packages.map(p=>p.publisher_account_id))].map(async id => { try { profiles.set(id,await api(`/v1/store/publishers/${encodeURIComponent(id)}`)); } catch {} }));
 for (const p of packages) {
  const profile = profiles.get(p.publisher_account_id);
  const card = el('article',{class:'card'},el('div',{class:'card-top'},el('h2',{},p.name),badge('approved')),
   el('p',{class:'muted'},`${t(p.kind)} · ${p.version}`),el('p',{},`${t('publishedBy')}: ${profile?.display_name || p.publisher_account_id}`),
   el('p',{class:'mono'},p.publisher_account_id),el('p',{class:'mono'},p.image || `SHA-256: ${p.sha256}`));
  const links = el('div',{class:'support'});
  for (const [key,url] of [['website',profile?.website],['support',profile?.support_url]]) {
   if (url && /^https:\/\//i.test(url)) links.append(el('a',{href:url,target:'_blank',rel:'noopener noreferrer'},t(key+'Link')));
  }
  card.append(links,el('div',{class:'actions'},button(t('report'),()=>{
   if (!token) { $('login').showModal(); return; }
   reportTarget = p; navigate('reports');
  })));
  grid.append(card);
 }
}
function filters(root, states) {
 const select = el('select',{'aria-label':t('status')},el('option',{value:''},t('all')),...states.map(s=>el('option',{value:s},t(s))));
 select.value = filter;
 select.addEventListener('change',()=>{filter=select.value;before=null;load();});
 root.append(el('div',{class:'filter'},label('status',select),before ? button(t('newest'),()=>{before=null;load();}) : null));
}
function pagination(root, next) { if (next) root.append(button(t('more'),()=>{before=next;load();})); }
function openDecision(row, status, isReport = false) {
 decision = {row,status,isReport}; $('decision').querySelector('[data-i18n=reviewNote]').textContent=t('reviewNote'); $('decision-title').textContent=t(status); $('decision-target').textContent=`${row.kind} / ${row.name} · ${row.version}`;
 $('decision-form').reset(); $('decision-error').textContent=''; $('decision').showModal();
}
function openSafety(row, scope) {
 const state = scope==='package' ? row.package_safety : row.safety;
 const disabled = !state.disabled;
 openDecision(row,scope==='package' ? (disabled?'suspendPackage':'resumePackage') : (disabled?'disableVersion':'restoreVersion'));
 decision.safety = {scope,disabled,expected_revision:state.revision};
 $('decision').querySelector('[data-i18n=reviewNote]').textContent=t('safetyNote');
}
async function download(row) {
 try {
  const blob = await api(`/v1/store/portal/releases/${releasePath(row)}/archive`,{raw:true});
  const url = URL.createObjectURL(blob), link = el('a',{href:url,download:`${row.name}-${row.version}.tar.gz`});
  link.click(); setTimeout(()=>URL.revokeObjectURL(url),1000);notice(t('downloaded'));
 } catch (e) { notice(e.message,true); }
}
const releasePath = r => [r.kind,r.name,r.version].map(encodeURIComponent).join('/');
async function releaseList(root) {
 const stats = el('div',{class:'stats'});
 for (const s of ['pending','approved','rejected','withdrawn']) stats.append(el('div',{class:'stat'},el('strong',{},me.stats[s]),t(s)));
 root.append(stats); filters(root,['pending','approved','rejected','withdrawn']);
 const data = await api(`/v1/store/portal/releases?${new URLSearchParams({...before ? {before} : {},...filter ? {status:filter} : {}})}`);
 if (!data.items.length) root.append(el('div',{class:'empty'},t('empty')));
 for (const r of data.items) {
  const own = r.publisher_account_id === me.account_id;
  const actions = el('div',{class:'actions'});
  if (me.is_operator && !own && ['pending','withdrawn'].includes(r.status)) actions.append(button(t(r.status==='withdrawn'?'restore':'approve'),()=>openDecision(r,'approved'),'primary'));
  if (me.is_operator && !own && r.status==='pending') actions.append(button(t('reject'),()=>openDecision(r,'rejected'),'danger'));
  if ((own || me.is_operator) && ['pending','approved'].includes(r.status)) actions.append(button(t('withdraw'),()=>openDecision(r,'withdrawn'),'danger'));
  if (me.is_operator) {
   for (const [scope,state] of [['version',r.safety],['package',r.package_safety]]) {
    const key = scope==='package' ? (state.disabled?'resumePackage':'suspendPackage') : (state.disabled?'restoreVersion':'disableVersion');
    const action = button(t(key),()=>openSafety(r,scope),state.disabled?'':'danger');
    action.disabled = own && state.disabled; actions.append(action);
   }
  }
  if (r.kind==='extensions') actions.append(button(t('preview'),()=>download(r)));
  root.append(el('article',{class:'card'},el('div',{class:'card-top'},el('h2',{},`${r.name} · ${r.version}`),badge(r.status)),
   el('p',{class:'muted'},t(r.kind)),el('p',{class:'mono'},`${t('publisher')}: ${r.publisher_account_id}`),time(r.updated_at),
   r.reason ? el('p',{class:'row-note'},r.reason) : null,
   r.safety.disabled ? el('p',{class:'row-note'},`${t('versionDisabled')}: ${r.safety.reason}`) : null,
   r.package_safety.disabled ? el('p',{class:'row-note'},`${t('packageSuspended')}: ${r.package_safety.reason}`) : null,
   el('details',{},el('summary',{},t('manifest')),el('pre',{},JSON.stringify(r.manifest,null,2))),actions));
 }
 pagination(root,data.next_cursor);
}
function profileForm(root) {
 const p=me.profile, form=el('form',{class:'form card'},el('p',{class:'muted'},t('profileNote')),
  label('displayName',el('input',{name:'display_name',required:true,maxlength:80,value:p.display_name})),
  label('website',el('input',{name:'website',type:'url',maxlength:2048,value:p.website})),
  label('support',el('input',{name:'support_url',type:'url',maxlength:2048,value:p.support_url})),
  el('button',{type:'submit',class:'primary'},t('save')));
 formSubmit(form,async data=>{ await api('/v1/store/portal/profile',{method:'PUT',data:Object.fromEntries(data)}); me=await api('/v1/store/portal/me'); notice(t('saved')); });
 root.append(form);
}
function publishForm(root) {
 const kind=el('select',{name:'kind'},...['containers','extensions'].map(s=>el('option',{value:s},t(s))));
 const image=el('input',{name:'image',required:true,placeholder:'localhost:5002/xcast/example@sha256:…',maxlength:2048});
 const archive=el('input',{name:'archive',type:'file',accept:'.gz,.tgz,application/gzip'});
 const imageLabel=label('image',image), archiveLabel=label('archive',archive);archiveLabel.hidden=true;
 kind.addEventListener('change',()=>{const c=kind.value==='containers';imageLabel.hidden=!c;archiveLabel.hidden=c;image.required=c;archive.required=!c;});
 const form=el('form',{class:'form card'},el('p',{class:'muted'},t('submitNote')),label('kind',kind),fields([
  ['name',el('input',{name:'name',required:true,pattern:'[a-z0-9](?:[a-z0-9_]|-){0,127}',maxlength:128})],
  ['version',el('input',{name:'version',required:true,value:'1.0.0',maxlength:128})],
  ['minimum',el('input',{name:'minimum',required:true,value:'0.1.0',maxlength:128})]
 ]),imageLabel,archiveLabel,el('button',{type:'submit',class:'primary'},t('submit')));
 formSubmit(form,async data=>{
  const body=data.get('kind')==='containers' ? {name:data.get('name'),version:data.get('version'),image:data.get('image'),min_xcast_version:data.get('minimum'),publisher_account_id:me.account_id} : data.get('archive');
  if (body instanceof File && (!body.size || body.size>64*1024*1024)) throw new Error(t('packageLimit'));
  await api(`/v1/store/${data.get('kind')}/${encodeURIComponent(data.get('name'))}/versions/${encodeURIComponent(data.get('version'))}`,{method:'POST',data:body,headers:{'X-XCast-Min-Version':data.get('minimum'),...(body instanceof File ? {'Content-Type':'application/gzip'} : {})}});
  before=null;filter='pending';view='releases'; await load();notice(t('submitted'));
 }); root.append(form);
}
function reportForm(root) {
 if (!reportTarget) return;
 const r=reportTarget;
 const form=el('form',{class:'form card'},el('h2',{},`${t('report')}: ${r.name} · ${r.version}`),el('p',{class:'muted'},t('reportNote')),
  label('category',el('select',{name:'category'},...['malware','privacy','broken','abuse'].map(s=>el('option',{value:s},t(s))))),
  label('details',el('textarea',{name:'reason',rows:4,required:true,maxlength:4000})),
  el('div',{class:'actions'},el('button',{type:'submit',class:'primary'},t('sendReport')),button(t('cancel'),()=>{reportTarget=null;load();})));
 formSubmit(form,async data=>{await api('/v1/store/portal/reports',{method:'POST',data:{kind:r.kind,name:r.name,version:r.version,...Object.fromEntries(data)}});reportTarget=null;await load();notice(t('saved'));});root.append(form);
}
async function reportList(root) {
 reportForm(root);filters(root,['open','resolved','dismissed']);
 const data=await api(`/v1/store/portal/reports?${new URLSearchParams({...before ? {before} : {},...filter ? {status:filter} : {}})}`);
 if (!data.items.length) root.append(el('div',{class:'empty'},t('empty')));
 for (const r of data.items) root.append(el('article',{class:'card'},el('div',{class:'card-top'},el('h2',{},`#${r.id} · ${r.name} · ${r.version}`),badge(r.status)),
  el('p',{class:'muted'},t(r.category)),el('p',{class:'row-note'},r.reason),r.resolution ? el('p',{},`${t('resolution')}: ${r.resolution}`) : null,time(r.updated_at),
  me.is_operator && r.status==='open' ? el('div',{class:'actions'},button(t('resolve'),()=>openDecision(r,'resolved',true),'primary'),button(t('dismiss'),()=>openDecision(r,'dismissed',true))) : null));
 pagination(root,data.next_cursor);
}
async function auditList(root) {
 root.append(el('p',{class:'muted'},t('auditNote')));
 const data=await api(`/v1/store/portal/audit?${new URLSearchParams(before ? {before} : {})}`);
 if (before) root.append(button(t('newest'),()=>{before=null;load();}));
 for (const a of data.items) root.append(el('article',{class:'card'},el('h3',{},`#${a.id} · ${t(a.action)}`),el('p',{class:'mono'},`${a.kind} / ${a.name} ${a.version}`),
  el('p',{class:'muted'},`${t('actor')}: ${a.actor_account_id || t('localCLI')}`),el('p',{class:'row-note'},a.reason),time(a.created_at)));
 pagination(root,data.next_cursor);
}
let enterpriseTeam = '', lastScimToken = null, samlMetaXml = '';
function parseCsvList(raw) {
 return String(raw || '').split(/[\n,]/).map(s => s.trim()).filter(Boolean);
}
async function enterprisePanel(root) {
 const teams = await api('/v1/teams');
 if (!Array.isArray(teams) || !teams.length) {
  root.append(el('div', {class:'empty'}, t('noTeams')));
  return;
 }
 if (!teams.some(tm => String(tm.id) === enterpriseTeam)) {
  enterpriseTeam = String(teams[0].id);
  lastScimToken = null;
  samlMetaXml = '';
 }
 const teamSel = el('select', {onchange: e => { enterpriseTeam = e.target.value; lastScimToken = null; samlMetaXml = ''; load(); }},
  ...teams.map(tm => el('option', {value:String(tm.id), selected:String(tm.id)===enterpriseTeam}, `${tm.name} (${tm.role})`))
 );
 root.append(el('article', {class:'card'}, label('team', teamSel)));
 const tid = encodeURIComponent(enterpriseTeam);
 const [sso, domains, scim, policyRes, auditRes] = await Promise.all([
  api(`/v1/teams/${tid}/sso`).catch(e => ({_err:e.message})),
  api(`/v1/teams/${tid}/domains`).catch(() => []),
  api(`/v1/teams/${tid}/scim-tokens`).catch(() => []),
  api(`/v1/teams/${tid}/policy`),
  api(`/v1/teams/${tid}/audit-logs?limit=25`).catch(() => ({entries:[]})),
 ]);
 const p = policyRes?.policy || {};

 const ssoForm = el('form', {class:'card'},
  el('h2', {}, t('entSso')),
  sso._err ? el('p', {class:'muted'}, sso._err) : fields([
   ['protocol', el('select', {name:'protocol'},
    el('option', {value:'oidc', selected:(sso.protocol||'oidc')==='oidc'}, 'OIDC'),
    el('option', {value:'saml', selected:sso.protocol==='saml'}, 'SAML 2.0'))],
   ['defaultRole', el('select', {name:'default_role'},
    ...['member','admin','security_admin','auditor'].map(r => el('option', {value:r, selected:(sso.default_role||'member')===r}, r)))],
   ['enforced', el('input', {name:'enforced', type:'checkbox', checked:!!sso.enforced})],
   ['entityId', el('input', {name:'entity_id', value:sso.entity_id||''})],
   ['ssoUrl', el('input', {name:'sso_url', value:sso.sso_url||''})],
   ['samlSpEntity', el('input', {name:'saml_sp_entity_id', value:sso.saml_sp_entity_id||''})],
   ['samlAcs', el('input', {name:'saml_acs_url', value:sso.saml_acs_url||''})],
   ['samlCertPem', el('textarea', {name:'saml_certificate_pem', rows:3, placeholder:'-----BEGIN CERTIFICATE-----'})],
  ]),
  el('div', {class:'actions'},
   sso._err ? null : el('button', {type:'submit', class:'primary'}, t('saveSso')),
   button(t('loadSamlMeta'), async () => {
    samlMetaXml = await api(`/v1/sso/${tid}/saml/metadata`, {text:true});
    load();
   }),
   samlMetaXml ? button(t('copyXml'), async () => {
    await navigator.clipboard?.writeText(samlMetaXml);
    notice(t('saved'));
   }) : null
  ),
  samlMetaXml ? el('pre', {class:'mono'}, samlMetaXml) : null
 );
 formSubmit(ssoForm, async data => {
  const payload = {
   protocol: data.get('protocol') || 'oidc',
   default_role: data.get('default_role') || 'member',
   enforced: !!ssoForm.querySelector('[name=enforced]')?.checked,
  };
  for (const key of ['entity_id','sso_url','saml_sp_entity_id','saml_acs_url','saml_certificate_pem']) {
   const v = String(data.get(key) || '').trim();
   if (v) payload[key] = v;
  }
  await api(`/v1/teams/${tid}/sso`, {method:'PUT', data:payload});
  await load(); notice(t('saved'));
 });
 root.append(ssoForm);

 if (!sso._err) {
  const metaTextarea = el('textarea', {name:'metadata_xml', rows:5, placeholder:'<md:EntityDescriptor xmlns:md="urn:oasis:names:tc:SAML:2.0:metadata" ...>'});
  const metaFile = el('input', {type:'file', accept:'.xml,application/xml,text/xml'});
  metaFile.addEventListener('change', async () => {
   const file = metaFile.files?.[0];
   if (!file) return;
   if (file.size > 256 * 1024) { notice(t('idpMetaLimit'), true); metaFile.value = ''; return; }
   metaTextarea.value = await file.text();
  });
  const metaForm = el('form', {class:'card'},
   el('h2', {}, t('importIdpMeta')),
   el('p', {class:'muted'}, t('idpMetaNote')),
   label('idpMetaFile', metaFile),
   label('idpMetaXml', metaTextarea),
   fields([
    ['defaultRole', el('select', {name:'default_role'},
     ...['member','admin','security_admin','auditor'].map(r => el('option', {value:r, selected:(sso.default_role||'member')===r}, r)))],
    ['enforced', el('input', {name:'enforced', type:'checkbox', checked:!!sso.enforced})],
    ['samlSpEntity', el('input', {name:'sp_entity_id', value:sso.saml_sp_entity_id||''})],
    ['samlAcs', el('input', {name:'acs_url', value:sso.saml_acs_url||''})],
   ]),
   el('div', {class:'actions'}, el('button', {type:'submit', class:'primary'}, t('importIdpMeta')))
  );
  formSubmit(metaForm, async data => {
   const xml = String(data.get('metadata_xml') || '').trim();
   if (!xml) throw new Error(t('idpMetaRequired'));
   if (new TextEncoder().encode(xml).length > 256 * 1024) throw new Error(t('idpMetaLimit'));
   const payload = {
    metadata_xml: xml,
    default_role: data.get('default_role') || 'member',
    enforced: !!metaForm.querySelector('[name=enforced]')?.checked,
   };
   for (const key of ['sp_entity_id', 'acs_url']) {
    const v = String(data.get(key) || '').trim();
    if (v) payload[key] = v;
   }
   await api(`/v1/teams/${tid}/sso/import-metadata`, {method:'POST', data:payload});
   await load(); notice(t('idpMetaImported'));
  });
  root.append(metaForm);
 }

 const domCard = el('article', {class:'card'}, el('h2', {}, t('domains')));
 for (const d of (Array.isArray(domains) ? domains : [])) {
  domCard.append(el('div', {class:'card-top'},
   el('span', {}, `${d.domain} · ${t(d.verified ? 'verified' : 'pendingVerify')} (${d.capture_mode})`),
   el('div', {class:'actions'},
    !d.verified ? button(t('verifyDomain'), async () => {
     await api(`/v1/teams/${tid}/domains/${encodeURIComponent(d.id)}/verify`, {method:'POST', data:{proof_token:d.verification_token}});
     await load(); notice(t('saved'));
    }) : null,
    button(t('revoke'), async () => {
     await api(`/v1/teams/${tid}/domains/${encodeURIComponent(d.id)}`, {method:'DELETE'});
     await load(); notice(t('saved'));
    })
   )
  ), el('p', {class:'mono'}, d.verification_token));
 }
 const domForm = el('form', {}, fields([
  ['domain', el('input', {name:'domain', required:true, placeholder:'corp.example'})],
  ['captureMode', el('select', {name:'capture_mode'},
   ...['enforce_sso','invite','none'].map(m => el('option', {value:m}, m)))]
 ]), el('div', {class:'actions'}, el('button', {type:'submit', class:'primary'}, t('claimDomain'))));
 formSubmit(domForm, async data => {
  await api(`/v1/teams/${tid}/domains`, {method:'POST', data:{domain:String(data.get('domain')||'').trim(), capture_mode:data.get('capture_mode')}});
  await load(); notice(t('saved'));
 });
 domCard.append(domForm);
 root.append(domCard);

 const scimCard = el('article', {class:'card'}, el('h2', {}, t('scimTokens')));
 if (lastScimToken) {
  scimCard.append(el('p', {class:'muted'}, t('tokenOnceNote')), el('p', {class:'mono'}, lastScimToken.token));
 }
 for (const tok of (Array.isArray(scim) ? scim : [])) {
  scimCard.append(el('div', {class:'card-top'},
   el('span', {}, `${tok.label} · ${t(tok.revoked ? 'revoked' : 'active')}`),
   tok.revoked ? null : el('div', {class:'actions'}, button(t('revoke'), async () => {
    await api(`/v1/teams/${tid}/scim-tokens/${encodeURIComponent(tok.id)}`, {method:'DELETE'});
    await load(); notice(t('saved'));
   }))
  ));
 }
 const scimForm = el('form', {}, fields([
  ['tokenLabel', el('input', {name:'label', required:true, placeholder:'okta-prod'})]
 ]), el('div', {class:'actions'}, el('button', {type:'submit', class:'primary'}, t('createToken'))));
 formSubmit(scimForm, async data => {
  lastScimToken = await api(`/v1/teams/${tid}/scim-tokens`, {method:'POST', data:{label:String(data.get('label')||'').trim()}});
  await load(); notice(t('saved'));
 });
 scimCard.append(scimForm);
 root.append(scimCard);

 const polForm = el('form', {class:'card'},
  el('h2', {}, `${t('entPolicy')} (v${policyRes?.version ?? 0})`),
  fields([
   ['requireSso', el('input', {name:'require_sso', type:'checkbox', checked:!!p.require_sso})],
   ['require2fa', el('input', {name:'require_2fa', type:'checkbox', checked:!!p.require_2fa})],
   ['cloudSync', el('input', {name:'sync_allowed', type:'checkbox', checked:p.sync_allowed !== false})],
   ['requireE2ee', el('input', {name:'sync_require_e2ee', type:'checkbox', checked:!!p.sync_require_e2ee})],
   ['aiAllowed', el('input', {name:'ai_allowed', type:'checkbox', checked:p.ai_allowed !== false})],
   ['blockUnlisted', el('input', {name:'block_unlisted_extensions', type:'checkbox', checked:!!p.block_unlisted_extensions})],
   ['retentionDays', el('input', {name:'audit_retention_days', type:'number', min:1, max:3650, value:String(p.audit_retention_days ?? 365)})],
   ['maxStaleHours', el('input', {name:'policy_max_stale_hours', type:'number', min:1, max:720, value:String(p.policy_max_stale_hours ?? 168)})],
   ['ipAllowlist', el('textarea', {name:'ip_allowlist', rows:2}, (p.ip_allowlist||[]).join(', '))],
   ['allowedExts', el('textarea', {name:'allowed_extensions', rows:2}, (p.allowed_extensions||[]).join(', '))],
   ['allowedModels', el('textarea', {name:'allowed_ai_models', rows:2}, (p.allowed_ai_models||[]).join(', '))],
   ['blockedWebsites', el('textarea', {name:'blocked_websites', rows:2}, (p.blocked_websites||[]).join(', '))],
  ]),
  el('div', {class:'actions'}, el('button', {type:'submit', class:'primary'}, t('savePolicy')))
 );
 formSubmit(polForm, async data => {
  const chk = name => !!polForm.querySelector(`[name=${name}]`)?.checked;
  const body = {
   schema_version: 1,
   org_id: enterpriseTeam,
   require_sso: chk('require_sso'),
   require_2fa: chk('require_2fa'),
   sync_allowed: chk('sync_allowed'),
   sync_require_e2ee: chk('sync_require_e2ee'),
   ai_allowed: chk('ai_allowed'),
   block_unlisted_extensions: chk('block_unlisted_extensions'),
   audit_retention_days: Number(data.get('audit_retention_days') || 365),
   policy_max_stale_hours: Number(data.get('policy_max_stale_hours') || 168),
   ip_allowlist: parseCsvList(data.get('ip_allowlist')),
   allowed_extensions: parseCsvList(data.get('allowed_extensions')),
   allowed_ai_models: parseCsvList(data.get('allowed_ai_models')),
   blocked_websites: parseCsvList(data.get('blocked_websites')),
  };
  await api(`/v1/teams/${tid}/policy`, {method:'PUT', data:body});
  await load(); notice(t('saved'));
 });
 root.append(polForm);

 const auditCard = el('article', {class:'card'},
  el('div', {class:'card-top'}, el('h2', {}, t('entAudit')),
   el('div', {class:'actions'}, button(t('pruneAudit'), async () => {
    const res = await api(`/v1/teams/${tid}/audit-logs/prune`, {method:'POST'});
    await load(); notice(`${t('prunedCount')}: ${res?.pruned ?? 0}`);
   }))
  )
 );
 for (const ev of (auditRes?.entries || [])) {
  auditCard.append(el('p', {class:'mono'}, `#${ev.seq} ${ev.action} · ${ev.outcome} · ${ev.actor_kind} -> ${ev.target || '-'} (${ev.created_at})`));
 }
 root.append(auditCard);
}
async function load() {
 const version=++generation, root=el('div');translateShell();$('content').setAttribute('aria-busy','true');
 $('content').replaceChildren(el('p',{class:'muted'},t('loading')));
 try {
  const currentMe=token ? await api('/v1/store/portal/me') : null;
  if (version!==generation) return;
  me=currentMe;
  translateShell();
  if (view!=='catalog' && !me) root.append(el('div',{class:'empty'},el('p',{},t('loginRequired')),button(t('signIn'),()=>$('login').showModal(),'primary')));
  else if (view==='catalog') await catalog(root);
  else if (view==='releases') await releaseList(root);
  else if (view==='publish') publishForm(root);
  else if (view==='reports') await reportList(root);
  else if (view==='profile') profileForm(root);
  else if (view==='enterprise' && me) await enterprisePanel(root);
  else if (view==='audit' && me.is_operator) await auditList(root);
  if (version===generation) $('content').replaceChildren(root);
 } catch (e) {
  if (version===generation) {
   notice(e.message,true);$('content').replaceChildren(el('div',{class:'empty'},t('error')));
   if (e.status===401) { token='';minted=false;me=null;translateShell(); }
  }
 } finally { if(version===generation) $('content').setAttribute('aria-busy','false'); }
}
$('language').value=choice;
$('language').addEventListener('change',()=>{choice=$('language').value;try{localStorage.setItem('xcast-store-language',choice);}catch{}load();});
$('refresh').onclick=()=>{notice();load();};
$('session').onclick=async()=>{
 if (!token) { $('login-error').textContent='';$('login').showModal();return; }
 try {if(minted) await api('/v1/tokens/current',{method:'DELETE'});token='';me=null;minted=false;reportTarget=null;before=null;filter='';enterpriseTeam='';lastScimToken=null;samlMetaXml='';view='catalog';$('decision').close();load();}catch(e){notice(e.message,true);}
};
$('cancel-login').onclick=()=>$('login').close();
$('login').addEventListener('close',()=>$('login-form').reset());
$('login-form').addEventListener('submit',async event=>{
 event.preventDefault();const form=event.currentTarget, submit=form.querySelector('[type=submit]');submit.disabled=true;$('login-error').textContent='';
 try {
  const data=new FormData(form);token=data.get('token').trim();minted=false;
  if(!token){const session=await api('/v1/login',{method:'POST',data:{email:data.get('email'),password:data.get('password'),device_name:'XCast Store Console'}});token=session.token;minted=true;}
  me=await api('/v1/store/portal/me');$('login').close();await load();
 } catch(e){token='';me=null;$('login-error').textContent=e.message;}finally{submit.disabled=false;}
});
$('register').onclick=async()=>{
 const submit=$('register');submit.disabled=true;$('login-error').textContent='';
 try {const data=new FormData($('login-form'));await api('/v1/auth/register',{method:'POST',data:{email:data.get('email'),password:data.get('password')}});$('login-error').textContent=t('registered');}
 catch(e){$('login-error').textContent=e.message;}finally{submit.disabled=false;}
};
$('cancel-decision').onclick=()=>$('decision').close();
$('decision-form').addEventListener('submit',async event=>{
 event.preventDefault();const submit=event.currentTarget.querySelector('[type=submit]');submit.disabled=true;$('decision-error').textContent='';
 try {
  const {row,status,isReport,safety}=decision, reason=new FormData(event.currentTarget).get('reason');
  if (safety) await api(`/v1/store/portal/releases/${releasePath(row)}/safety`,{method:'POST',data:{...safety,reason}});
  else await api(isReport ? `/v1/store/portal/reports/${row.id}/decision` : `/v1/store/portal/releases/${releasePath(row)}/decision`,{method:'POST',data:{status,reason,expected_revision:row.revision}});
  $('decision').close();await load();notice(t('saved'));
 } catch(e){$('decision-error').textContent=e.message;}finally{submit.disabled=false;}
});
load();
