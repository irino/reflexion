# Golden master 決定事項（Phase 1a、2026-11-29）

`../reference/golden-master.yaml` の確定記録。生成方法: aikonlee 版 OpenAPI
（v6.5.1、コミット 0fc7616）を正本とし、実測差分（`golden-master-diffs.md`
項目1〜21）を下記のとおり反映した。生成スクリプトは
`../reference/build-golden-master.py`（再生成可能）。

## 仕様同士の構造比較（aikonlee 版 vs 公式同梱版 v6.3.37）

- パス／オペレーション: aikonlee 96パス・151オペレーション、公式 91パス・
  143オペレーション。公式のみに存在するオペレーションは **0件**、
  operationId の不一致も **0件**。aikonlee の追加は8オペレーション
  （Link Monitors 5件、トンネル削除、CPU最適化取得、ハードウェア設定）と
  追加スキーマ3件（CpuOptimization、LinkMonitor、LinkMonitorRequest）。
- 共有部分の深い差分は **5件のみ**: `GET /members` のクエリパラメータ追加
  （q、state、sort）、`GET /tokens` のパラメータ追加（_t）、
  `PUT /qosPolicies/{id}` の 400 レスポンス追加、`Interface.devId` /
  `parentDevId` への nullable 追加。いずれも aikonlee 側を正として採用。
- 詳細は `../reference/spec-diff-structural.txt` と `../reference/spec-diff-deep.txt`。

## 項目別の解消（golden-master-diffs.md の番号に対応）

| # | 解消 |
|---|---|
| 1 | **仕様に反映**: `POST /users/login` を追加。`LoginResponse` を実測ボディ `{name, status}` に修正し、JWT は `Refresh-JWT` ヘッダで返すことを明記。 |
| 2 | **仕様に反映（注記）**: ユーザーAPIの認証の正は JWT（Bearer）。APIKEY 単独では認証にならない旨を golden master の説明文に明記（オペレーション単位の OR 宣言は上流継承のまま残す）。 |
| 3 | **仕様に反映**: `Refresh-JWT` ヘッダコンポーネントを新設し、組織作成・組織選択・アカウント選択の 201 レスポンスに付与。 |
| 4 | **Phase 3 実装ノート**: defaultOrg が無いアカウントで 500 を返すのは現行 Backend の欠陥。Rust Backend では 500 にせず、空結果または 4xx で返す（互換対象外として明記）。 |
| 5 | **仕様で確認済み**: `OrganizationRequest` は `group` を含み必須（name、group、encryptionMethod）。追加変更なし。 |
| 6 | **Phase 3 実装ノート**: 招待時の defaultOrg 前提とロール制約（owner は account スコープのみ）は Rust Backend の実装仕様として引き継ぐ。 |
| 7 | 項目14で原因確定済みのためクローズ。 |
| 8 | **仕様で確認済み＋補完**: aikonlee 版の `Member` スキーマは既にフラットな二重アンダースコアキーで実測と一致。実測にあった `user_mfa_enabled` だけを追加。 |
| 9 | **仕様に反映（注記）**: `GET /tunnels` の説明に「isActive=true のみ、deviceA/deviceB は populate、動的フィールド付与」を明記。 |
| 10 | **仕様に反映（注記）**: `POST /tokens` の説明に「トークン値はサーバ生成、クライアント送信値は破棄」を明記。 |
| 11 | **仕様で確認済み**: 専用エンドポイントは設けず `PUT /devices/{id}` の `isApproved` が正。追加変更なし。 |
| 12 | 比較対象の確定として記録（本書の構造比較がその実施結果）。 |
| 13 | **仕様に反映（注記）**: 空の `Refresh-JWT` はローテーションなしを意味し、クライアントは無視すること、サーバは空ヘッダを送らないことを golden master の説明文に明記。Frontend は対応済み。 |
| 14 | **Phase 3 実装ノート**: Rust Backend は通知既定設定を DB シードに依存せず、コード側の既定値で組織作成が通るようにする（現行の `reading 'rules'` 500 を再現しない）。 |
| 15 | **仕様に反映（注記）**: `GET /notificationsConf` の説明に「org / account / group のいずれか1つが必須、無指定は 400」を明記。 |
| 16 | **仕様に反映（注記）**: DELETE の成功応答は空ボディがあり得ること、クライアントは空の 2xx を null として扱うことを説明文に明記（pathlabels の DELETE は仕様側も 204 で整合）。 |
| 17 | **Phase 3 実装ノート**: jobs / qosPolicies / appidentifications / invoices の 500 は現行ビルド固有の不具合。Rust Backend では仕様どおり応答する（互換対象外）。 |
| 18 | 項目21と一体で扱う（下記「未決事項」）。登録の必須フィールドのうち公式実測分は `RegisterRequest` に反映済み。 |
| 19 | **仕様に反映**: `AccessTokenRequest` の必須を accessKeyPermissionTo / accessKeyRole / accessKeyEntity の3点に修正（従来は必須指定なし）。 |
| 20 | **決定改訂（2026-11-29、本人）**: 当初の「当面課さない／最終段階で実装」を取り消し、captcha 対応を前倒しで実装した。golden master には `captcha`（任意、login/register）と `GET /public/config` を収載。Frontend は公開設定を取得し、enforced のときだけ Turnstile ウィジェットを表示して token を送る。取得できない場合（公式版には当該エンドポイントが無い）は公式版互換のため「強制なし」として扱う（フォーク React の fail-closed とは異なる意図的な仕様）。Rust Backend（Phase 3）では共有設定の captchaEnforced / captchaKey / captchaSiteKey を読んで検証する。 |
| 21 | **決定済み（2026-11-29、本人）**: aikonlee 版の厳格化を全面採用。`RegisterRequest` の必須に companySize / serviceType / numSites を加え、country は2文字のパターン付きにした。Frontend の登録フォームにも3フィールド追加と country の2文字入力を反映済み（パッチ `frontend-register-validation.patch`）。 |

## 未決事項

なし（2026-11-29 時点）。登録バリデーション（項目18・21）は本人の決定で
aikonlee 版の厳格化を採用して解消した。

**改訂（2026-12-03、本人承認）**: 登録のワイヤ名はモデル側ではなくルート側に
合わせる。fork の登録ルート（routes/users.js、3か所）は `req.body.numberSites`
を読んでモデル項目 `numSites`（文字列・数字1〜10桁・必須）へ写像し、fork 同梱
OpenAPI も `numberSites`（integer）と定義する。項目21で golden master が採用した
`numSites` はワイヤ名としては fork に読まれないため、`RegisterRequest` の正規名を
`numberSites` に改訂し、型は integer／数字文字列の両受理（モデル側で文字列化）とした。
Rust Backend は後方互換のため旧名 `numSites` も alias で受け、内部保存名は
モデルの `numSites` のまま。Frontend／api-client の送信名は `numberSites`。

## BE-03: 生成 OpenAPI との差分記録（2026-12-08、パッチ49）

Rust Backend の生成 OpenAPI（`backend/openapi.json`）と golden master の
構造 diff（`backend/tests/openapi_diff.rs`）が稼働した。生成側に実スキーマが
あるオペレーションについて、乖離はすべて
`backend/openapi-deviations.yaml` に理由付きで記録されている（deliberate =
実測・設計どおりの Backend 契約として確定、undecided = 本人の判断待ち）。
記録のない乖離と、実在しなくなった記録（stale）は CI で落ちる。

### 判断待ち（undecided）

- **POST /api/members（request）**: golden master は fork の招待ペイロード
  （email、userFirstName、userLastName、userJobTitle、userId、userEntity、
  userPermissionTo、userRole）を宣言するが、Backend の `CreateMemberBody` は
  アドレス（username、email / user_email の alias 付き。api-client の送信経路）
  と、自由形式の role / group（その名前のまま）だけを読む。仕様形のリクエストの
  userRole / userPermissionTo は黙って落ち、メンバーは既定ロールで作られる。
  fork の招待フィールド名を採用して userRole 列挙を Backend のロールへ写像するか、
  Backend の縮小契約を正式形とするかは本人の判断待ち。
