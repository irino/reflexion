# Golden master 差分メモ（Phase 1 作業用）

golden master 第一候補（aikonlee 版 `backend/api/openapi.yaml`、96パス・150オペレーション）に対して、公式 Backend（v6.3.37、ホスト直接実行環境）で実測確認した差分・注意点の一覧。Frontend（Phase 2）の実装と実 Backend 疎通（2026-11-28）で得た知見。

## 認証まわり

1. **ログインのオペレーションが OpenAPI に無い**。実挙動は `POST /api/users/login`（`username` / `password`）。JWT はボディではなく **レスポンスヘッダ `Refresh-JWT`** で返る。ボディは `{"name": ..., "status": "logged in"}` のみで、OpenAPI の `LoginResponse` スキーマとも一致しない。→ golden master にオペレーション追加とスキーマ修正が必要。
2. **APIKEY ヘッダ単独では認証にならない**。OpenAPI は全オペレーションで `apiKey` と `bearerAuth` の OR を宣言しているが、実挙動では適当な APIKEY は 401 `{"error":"No auth token"}`（無認証と同じ）。ユーザー API の正は JWT（Bearer）のみ。
3. **JWT ローテーション**: 組織の作成（`POST /api/organizations`）と選択（`POST /api/organizations/select`）は、レスポンスヘッダ `Refresh-JWT` で新しい JWT を返し、ボディは対象組織の JSON。クライアントは追随が必要（Frontend 実装済み）。

## defaultOrg 依存（自己ホスト版の初期設定で踏む）

4. `GET /api/devices`、`GET /api/tokens`、`GET /api/tunnels` はサーバ側で `req.user.defaultOrg._id` を参照するため、**defaultOrg が無いアカウントでは 500**（`Cannot read properties of null (reading '_id')`）になる。OpenAPI からは読み取れない前提条件。
5. 組織作成 `POST /api/organizations` には **`group` が必須**で、これは ID ではなく組織モデルの必須文字列（グループ名、最大50文字）。
6. メンバー招待 `POST /api/members` は、招待する側に defaultOrg が無いと **400 `Invitation Fields Error`** になる（`checkMemberParameters` が defaultOrg を必須としている）。ロールは `owner` / `manager` / `viewer` で、`owner` は account スコープのみ、group / organization スコープは manager / viewer のみ。レスポンスは `{name, email, status: "user invited"}`。
7. 自己ホスト版の登録フローだけでは上記の初期設定が完結しない場合がある（テスト用アカウントでは組織作成が別の 500 `reading 'rules'` になった。SaaS 側フローが用意するアカウント権限の不足と推定）。Phase 3 の Rust Backend では、登録直後のアカウントでも破綻しない設計にすべき知見。

## レスポンス形状

8. **`GET /api/members` はフラット**。バックエンドのフィールド選択（ドットパス `user.name`、`organization._id` 等）は、レスポンスでは **`user_name`、`organization__id` のような二重アンダースコアのキー**に平坦化される。ネストしたオブジェクトではない。実測キー: `_id`, `user__id`, `user_name`, `user_email`, `user_mfa_enabled`, `to`, `account__id`, `account_name`, `group`, `organization__id`, `organization_name`, `role`。
9. `GET /api/tunnels` は defaultOrg の **`isActive: true` のトンネルのみ**を返し、`deviceA` / `deviceB` はデバイスドキュメントが populate される。さらに `interfaceADetails`、`tunnelStatusA` 等が動的に付与される（OpenAPI の Tunnel スキーマとの突き合わせが必要）。
10. トークン作成 `POST /api/tokens` は、クライアントが送った `token` 値をサーバ側で除去し、値を生成する。リクエストは実質 `name` と `org` のみ。
11. デバイス承認は専用エンドポイントではなく `PUT /api/devices/:id` に `{"isApproved": true}` を送る形。

## Phase 2 完成作業での追加実測（2026-11-29、公式 Backend v6.3.37）

12. **公式 Backend 自身が完全な OpenAPI を同梱している**。`backend/api/openapi.yaml`（13,944行・91パス）と services 層が実体で、expressserver は OpenApiValidator でこの spec を強制する。旧来の routes/*.js は大半がコメントアウトされ、残るのは /api/users（認証系）と /api/portals 等のみ。golden master の突き合わせ対象は「aikonlee 版（14,671行）」と「公式同梱版（13,944行）」の2つが本命になる。
13. **`Refresh-JWT` ヘッダは「空文字列」で返ることがある**。認証ミドルウェア（authenticate.js）はローテーションしないレスポンスにも `Refresh-JWT: ''` をセットする。クライアントがこれを文字通り採用するとトークンが消え、以降の全リクエストが 401 `No auth token` になる（Frontend で実バグとして踏み、空値は無視するよう修正済み）。
14. **組織作成の 500 `reading 'rules'` の原因が確定**。組織作成時に `getDefaultNotificationsSettings` が、notifications コレクション内の **`name: 'Default notifications settings'`** ドキュメントの rules を読む。自己ホスト DB にはこのドキュメントが無く `response[0]` が undefined になる。本人の fleximanage-docker/mongo-init.js のシード（rules は15項目の空オブジェクト、コレクション名 `notifications` はモデルの登録名と一致）を投入すると組織作成が 201 で通るようになった。Ansible 環境にも seed-notifications.js として組み込み済み。これにより項目7は「アカウント権限の不足」ではなく「システム既定ドキュメントの欠落」が原因と訂正する。
15. **`GET /api/notificationsConf` はクエリパラメータ必須**（org / account / group のいずれか1つ）。パラメータなしは 400。`?org=<id>` では rules オブジェクトが返る。通知の解決 `PUT /api/notifications/{id}` も org を要し、ボディは `{resolve: true}` または `{status}`。
16. **DELETE の成功レスポンスは空ボディ**のことがある（pathlabels で実測）。クライアントは空の 2xx を JSON null として扱う必要がある。
17. このビルド固有の応答検証エラー（Frontend 側は仕様どおり実装し、エラー表示で受ける）: `GET /api/jobs` は `response should NOT have a body`（OpenApiValidator の応答検証で 500）、`GET /api/qosPolicies` は `/response/0/_id must be string` で 500、`GET /api/appidentifications` は `reading 'map'` で 500（プロビジョニング済みデータ前提）、`GET /api/invoices` は `Account does not have link to billing system` で 500（課金連携は SaaS 前提）。
18. 登録 `POST /api/users/register` の必須フィールドは実測で確定: email、password（ポリシー検証あり）、userFirstName、userLastName、**userJobTitle**、accountName、country（companySize / serviceType / numberSites / userPhoneNumber は任意）。確認メール内のリンクは `verify-account?id=<userId>&t=<token>` 形式で、検証は `POST /api/users/verify-account` に `{id, token}` を送る。
19. アクセストークン作成 `POST /api/accesstokens` の必須フィールドは `accessKeyPermissionTo` / `accessKeyRole` / `accessKeyEntity`（メンバー招待と同じ権限三つ組）。アカウントスコープの owner で作成でき、応答に生成された `token` が含まれる。

## aikonlee 版での追加実測（2026-11-29、v6.5.1 / コミット 0fc7616）

20. **ログインと登録に Cloudflare Turnstile の captcha が必須**。フォークは Google reCAPTCHA を Turnstile に置き換え、`POST /api/users/login`（`verifyUserLocal`）と `POST /api/users/register` の両方で `req.body.captcha` を検証する。既定設定（`captchaEnforced: true`、シークレット未設定）は fail-closed で、トークンが無いリクエストは全て **401 `Wrong Captcha`** になる。公式 v6.3.37 では captcha なしでログイン・登録できたため、captcha フィールドを持たない現行 Frontend はフォークの既定設定ではログインすらできない。回避は環境変数 `CAPTCHA_ENFORCED=false`（configs は任意キーを UPPER_SNAKE_CASE 環境変数で上書き可能）か、`CAPTCHA_KEY` に Turnstile シークレットを設定してクライアント側にウィジェットを実装すること。ローカル検証環境（Ansible）では前者を採用した。
    **決定（2026-11-29、本人）**: captcha の実装は必要だが最終段階で行う。当面の正は **CAPTCHA_ENFORCED=false 相当**（ログイン・登録に captcha を課さない）とし、golden master のログイン／登録操作にも captcha フィールドを含めない。最終段階で Frontend の Turnstile ウィジェットと Backend の検証を実装する際に、本項目を再オープンして仕様化する。
21. **登録のバリデーションが公式より厳しい**。アカウントモデルの必須項目に `companySize`（数値・ダッシュ・プラス、2〜15文字）、`serviceType`（英数・空白・ダッシュ、2〜20文字）、`numSites`（数値文字列）が加わり、`country` は **ちょうど2文字の英字**必須。公式では任意だった項目（項目18）であり、公式前提の登録フォーム（country 自由文＋3項目なし）はフォークでは 500 `accounts validation failed` になる。

## 使い方

Phase 1 で golden master を確定する際、このメモの各項目を「OpenAPI を実挙動に合わせて直す」か「Rust Backend で意図的に変える（互換対象外として明記）」のどちらかで解消し、解消したら項目にチェックを付ける。
