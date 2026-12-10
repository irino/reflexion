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

### 決定済み（undecided の解消）

- **POST /api/members（request）— 本人決定（2026-12-08）で fork の招待
  フィールド名を採用し、パッチ50で実装済み**: 当初は Backend の
  `CreateMemberBody` がアドレス（username、email / user_email の alias 付き）
  と自由形式の role / group だけを読み、仕様形リクエストの userRole /
  userPermissionTo が黙って落ちてメンバーが既定ロールで作られていた。
  決定により招待ペイロード（email、userFirstName、userLastName、
  userJobTitle、userId、userEntity、userPermissionTo、userRole）を全面採用した。
  - **userRole の写像**: Backend のメンバー role はプレーンな文字列
    （自前値は組織作成者の `admin` と従来既定の `user`）なので、写像は
    fork のロール名そのまま — 招待で作られたメンバーシップは `owner` /
    `manager` / `viewer` をそのまま保持する。fork の対象別パーミッション
    ビットマスク（`preDefinedPermissions`）は等価物がない（Backend は
    メンバーのロールから認可を導出しない）ため保存しない。
  - **userPermissionTo の写像**: `organization` → userEntity の組織
    （自アカウント内になければ 400）、`group` → group = userEntity、
    `account` → 既定組織の上に account スコープとして記録。対象は
    メンバーシップ payload の `to` に fork と同じキーで残る。
  - **バリデーション**: fork の `checkMemberParameters` /
    `validatePermissionCombination` を再現。招待フィールドの一部だけが
    ある場合は `Invitation Fields Error`、未知の userRole は `Illegal role`、
    owner の group / organization は `Illegal permission combination`、
    いずれも 400 で明示的に拒否する（黙って既定に落とさない）。同じ
    ユーザーへの同一レベルでの二重付与も fork と同じく 400 で拒否する。
  - **userId**: fork の POST はアドレス解決が正で userId は PUT 用。
    本 Backend はアドレスで見つからない場合のリンクヒントとしても受理する。
  - **userFirstName / userLastName / userJobTitle**: fork は未検証
    ユーザーを新規作成して持たせるが、本 Backend はユーザー行を作らない
    招待モデルのため、メンバーシップ payload にユーザー文書と同じキー名
    （firstName / lastName / jobTitle）で保持し、メンバー一覧の表示に使う。
  - **再現しなかった fork の意味論**: 付与レベルチェック
    （`checkMemberLevel`。3層メンバーシップモデルを持たないため）、
    未検証ユーザーの作成と招待メールによるパスワード設定フロー、
    perms ビットマスク。自分自身への招待の拒否は fork の 500 ではなく
    400 で再現した。
  - deviations に残るのは、従来フィールド role / group（自由形式）を
    生成スキーマが追加で宣言する点のみで、deliberate として記録した
    （招待フィールドのない従来形の後方互換）。

## PP-04: golden master の整形（2026-12-08、パッチ52）

Phase 1b（`reference/api-client-spike/FINDINGS.md`）で生成器を壊した
3種の形状を整形した。いずれも表現の衛生のみで意味は変えていない。
各変更は fork の実ソース（aikonlee 版）で裏取りした。再検証の水準は
「fork ソース＋標準パーサ検証＋生成器の実走」で、Node Backend の
実走は行っていない（その旨を明記する）。

### 1. `GET /version` の operationId

`versionGET` を追加した（他の操作の命名規則＝パスセグメントの連結＋
メソッド大文字）。全155操作が operationId を持つようになった。
`docs/api-client-coverage.md` の「154 operationIds」の記述も追随した。

### 2. YAML 汚染 enum（6箇所・汚染値10個）

汚染の発生源は golden master の生成過程そのもの:
`reference/build-golden-master.py` が PyYAML（YAML 1.1）の
safe_load → dump を通したため、fork 仕様書の無引用 `yes`/`no`/`on`/
`off` が真偽値に化けて `type: string` の下に書き戻された。再発防止の
警告を同スクリプトに明記した（YAML 1.2 ローダに替えない限り再生成
しないこと）。整形では全値を引用符付き文字列で書き、YAML 1.1/1.2
どちらのパーサでも文字列として読める形にした。

| 箇所 | Before | After | 根拠（fork ソース） |
|---|---|---|---|
| `Interface.dhcp` | `[true, false]` | `['yes', 'no']` | `backend/models/devices.js`: `dhcp` は String、`validateDHCP` は "yes or no"、既定 `'no'` |
| `Interface.internetAccess` | `['', true, false]` | `['', 'yes', 'no']` | 同モデル `internetAccess` の enum `['', 'yes', 'no']` |
| `DeviceSyncStatus.autoSync` | `[true, false]` | `['on', 'off']` | 同モデル `autoSync` の enum `['on', 'off']`（既定 `'on'`）。`backend/deviceLogic/sync.js` も `'on'` を書く |
| `DELETE /devices/{id}/dhcp/{dhcpId}` の `force` パラメータ | `[true, false]` | `['yes', 'no']` | `backend/services/DevicesService.js`: `force === 'yes'` で判定 |
| `DeviceResponseStatus` | enum `[timeout, null]` | enum `[timeout]`（`nullable: true` は維持） | fork は `error` に `'timeout'`（`handleRequestError`）か null（各所の `error: null`）を返す。null は `nullable` が正規の表現で、許容集合は不変 |
| `PeerCryptoAlg` | enum 中の null | 文字列 `'null'` として残置 | 汚染に見えて実在の値: `backend/models/peers.js` の `cryptoAlgsValues` に文字列 `'null'`（ESP の NULL 暗号）が含まれる |

波及: api-client の `models/devices.rs` の doc コメント3箇所が汚染
された読み（true/false）を写していたため実値に修正し、実ワイヤ値を
固定する単体テスト（`yes_no_and_on_off_enums_use_the_forks_string_values`）
を追加した。型は元々 `String` でワイヤ挙動は不変。Backend 側に
汚染値の埋め込みはなかった。

### 3. `AppIdentification` の `_id`/`id` — 写像の記録（削除はしない）

Phase 1b の時点では「重複した `id` を消す（`_id` を残す）」が候補
だったが、fork の実ソースを確認した結果、**両者は別の実在フィールド**
であり、どちらを消しても実ペイロードの読みが変わるため、削除は
行わない。確定した写像は次のとおり（仕様名＝ワイヤ名で同一）:

- **`_id`**: MongoDB の（サブ）ドキュメント ObjectId。24桁16進
  （仕様の minLength/maxLength 24 と一致）。custom 作成時は POST が
  採番する（`AppIdentificationsService.appIdentificationsPOST`）。
- **`id`**: アプリ識別自体の識別子（`backend/models/appIdentifications.js`
  の宣言フィールド、String、1〜24桁＝仕様の制約と一致）。
  `/appidentifications/custom/{id}`・`/imported/{id}` の検索キーであり、
  一覧応答（`getAllAppIdentifications`）で射影される。custom では
  POST が同じ ObjectId を両フィールドに代入するため `_id` と同値、
  imported ではインポート元リストの識別子（モデル側コメント:
  "Specific id here is needed in order to keep consistency with the
  imported app identifications list"）。

仕様側の変更は衛生のみ: 両プロパティに欠けていた `type: string` を
補い、上記の対応を description に記録した。

生成器への含意: `_id` と `id` を別プロパティとして保持できる生成器
（openapi-typescript 等）はそのまま生成できる。両者を同じ Rust
フィールド名に畳む progenitor / typify は、このスキーマだけは依然
として支援なしに生成できない。その場合の写像は手書き api-client の
既存規約を使う: `_id` → `id`、`id` → `legacy_id`
（`api-client/src/models/apps.rs`）。

### 再検証の証跡

- 標準検証: openapi-spec-validator 0.9.0 で整形後の全仕様が
  OpenAPI 3.0 として妥当。
- 生成器（全体）: openapi-typescript 7.13.0 が整形後の全仕様
  （155操作）を生成成功。`AppIdentification` は `_id` と `id` を
  別プロパティとして生成し、整形した enum は文字列リテラルの
  union になった。
- 生成器（progenitor 0.17.1、Phase 1b と同じ系）での縮小文書:
  - `/version` のみ（応答は 200 のみに絞った文書）: operationId
    なしでは Phase 1b と同じ `path /version is missing operation ID`
    で失敗し、`versionGET` 追加後は生成・コンパイル成功。
  - enum スキーマのみ（`Interface` とその参照先、`DeviceSyncStatus`、
    `DeviceResponseStatus`、`PeerCryptoAlg`）: 生成・コンパイル成功
    （Phase 1b では `unexpected value type` で失敗した箇所）。
  - DHCP 削除オペレーション（応答は 202 のみに絞った文書）:
    `force` パラメータ含み生成・コンパイル成功。
  - `AppIdentification` を含む文書: 上記のとおり Rust 名の衝突
    （`the Rust name 'id' is used by more than one property`）で
    失敗した。同じ文書に含まれる他の形状は、上記の個別の縮小文書で
    それぞれ通過を確認済み。
  - なお、応答に複数の異なるボディスキーマを持つオペレーション
    （例: `/version` の 200 `Version` と 500 `Error`）では
    progenitor 0.17.1 の既知の制限 `assertion failed:
    response_types.len() <= 1` が残る。これは Phase 1b で未分離
    だったパニックの発生条件を今回切り分けたもので、golden master
    の欠陥ではない（エラーボディは実在する）ため整形対象外。
- 回帰: Backend の `cargo test` 全通過（`openapi_diff` 5件・
  `route_audit` を含む）。整形した形状は注釈付き比較面に現れない
  ため deviations 記録の付け替えは不要だった。api-client も
  fmt / clippy / test / doc ゲート全通過。
- 同梱した既存不具合の修正: パッチ50の `backend/src/resources.rs`
  の doc コメント2箇所が private 項目 `resolve_invitation` への
  リンクで doc ゲート（`RUSTDOCFLAGS="-D warnings" cargo doc`）を
  落としていたため、プレーンなコード表記に直した（パッチ32と同種。
  PP-04 の整形とは無関係の既存分）。doc コメントは utoipa の生成
  OpenAPI の description にも流れるため、`backend/openapi.json` も
  再生成して同梱した（差分は当該 description 2文字列のみ）。
