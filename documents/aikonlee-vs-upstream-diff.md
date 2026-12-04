# aikonlee/fleximanage と本家（公式 v6.3.37）の差分詳細

作成: 2026-11-29
比較対象:

- **本家（公式）**: gitlab.com/flexiwangroup/fleximanage（dev 系統、backend/package.json の version は **6.3.37**）。手元の実物は `~/flexiwan-native/app/`（公式ソース一式）。
- **aikonlee 版**: github.com/aikonlee/fleximanage（コミット `0fc7616`、backend/package.json の version は **6.5.1**）。手元の実物は `~/workspace/reflexion/reference/fleximanage-aikonlee/`。
- 比較方法: 両ツリーのテキスト比較（OpenAPI の YAML 構造比較、package.json の JSON 比較、ファイル一覧と `diff -rq` による変更ファイル集計）。コードは実行していない。

## 要約

aikonlee 版は本家 v6.3.37 を土台に、**実行基盤の近代化（Node 22／主要依存のメジャー更新）＋新機能の追加（Link Monitors、CPU 最適化、ハードウェア設定、トンネル削除）＋React 製フロントエンドの同梱**を行ったフォークである。OpenAPI は本家の**完全な上位互換**（削除・変更はごく軽微なもののみ）で、MongoDB／Redis／kue の構成は本家から変わっていない。つまり「延命と機能追加」は進んでいるが、reflexion が課題とする「依存のセキュリティ維持負担」と「MongoDB（SSPL）」は解消されていない、という従来の評価は変わらない。

## 1. バージョンと実行基盤

| 項目 | 本家 | aikonlee 版 |
|---|---|---|
| backend バージョン | 6.3.37 | 6.5.1 |
| Node.js | 16 系（当時の実測で 16.20.2 で動作） | **engines で `>=22.22.2 <23` を明記**、`.nvmrc` あり |
| OpenAPI info | version 1.0.0 | 同一（変更なし） |

## 2. 依存関係（backend/package.json）

直接依存は本家 54 個 → aikonlee 版 52 個。主要なメジャー更新:

| パッケージ | 本家 | aikonlee 版 |
|---|---|---|
| mongoose | ^5.13.17 | **^7.0.0** |
| mongodb（ドライバ） | ^3.7.3 | **^6.0.0** |
| ws | ^6.2.2 | **^8.13.0** |
| axios | ^0.21.4 | **^1.21.1** |
| nodemailer | ^6.7.4 | **^10.5.0** |
| passport | ^0.6.0 | ^0.7.0 |
| passport-local-mongoose | ^5.0.1 | **^8.0.0** |
| cidr-tools | ^2.2.10 | **^13.0.4** |
| form-data | ^2.5.1 | **^4.0.6** |
| node-zendesk | ^2.2.0 | **^6.0.1** |
| serialize-javascript | ^6.0.0 | ^7.1.4 |
| uuid | ^9.0.0 | **^11.1.1** |
| node-forge | ^1.3.1 | ^1.4.3 |
| lodash | ^4.17.21 | ^4.17.23 |

追加された依存:

- **helmet** ^8.1.0（HTTP セキュリティヘッダ）
- **express-mongo-sanitize** ^2.2.0（NoSQL インジェクション対策）
- **dotenv** ^17.0.0（.env による設定読み込み）
- **yaml** ^2.9.1（後述の yamljs と置き換え）

削除・移動された依存:

- `assert`、`crypto-js` を削除
- `yamljs` を削除し `yaml` に置換
- `chai`、`chai-as-promised`、`migrate-mongoose` は本番依存から devDependencies へ移動（本家では本番側に入っていた）

開発依存も更新: jest ^26.6.3 → **^29.7.0**、eslint ^7.32.0 → **^8.57.1**（config-standard 17 系、eslint-plugin-n 追加）。`mongo-express`（dev）は削除。

## 3. OpenAPI（backend/api/openapi.yaml）の差分

- 行数: 本家 13,944 行 → aikonlee 版 14,671 行
- パス: 91 → **96**（削除 0、追加 5）
- オペレーション（operationId）: 143 → **151**（削除 0、追加 8）
- スキーマ: 166 → **169**（削除 0、追加 3）

### 3.1 追加されたパス／オペレーション

| メソッドとパス | 内容 |
|---|---|
| GET `/devices/{id}/cpu-optimization` | デバイスの CPU 最適化レコメンデーション取得 |
| PUT `/devices/{id}/hardware` | デバイスのハードウェア設定更新（VPP コア数、省電力） |
| GET / POST `/linkmonitors` | Link Monitor の一覧／作成 |
| GET / PUT / DELETE `/linkmonitors/{id}` | Link Monitor の取得／変更／削除 |
| DELETE `/tunnels/{tunnelId}` | トンネルの削除（本家は GET のみ） |

追加スキーマ: `CpuOptimization`、`LinkMonitor`、`LinkMonitorRequest`。

Link Monitors は公式ドキュメント（v6.5.1）の管理 UI サイドバーにも "Link Monitors" として存在する機能で、aikonlee 版が SaaS 側の新しめの機能を取り込んだものと見られる。トンネル削除も同様。

### 3.2 共通パスへの変更（3件のみ、いずれも軽微）

- `GET /members`: クエリパラメータ `q`（名前・メール検索）、`state`（状態フィルタ）、`sort`（ソート式）を追加。同梱 React UI のメンバー一覧の都合と見られる。
- `PUT /qosPolicies/{id}`: 400 レスポンス（Error スキーマ）を追加。
- `GET /tokens`: キャッシュバスティング用の `_t` パラメータを追加（org パラメータは維持）。

### 3.3 共通スキーマの変更（1件のみ）

- `Interface`: `devId` と `parentDevId` が **nullable** になった。それ以外はプロパティ名レベルで同一で、変更のあった共通スキーマはこの 1 件だけ。

**結論: aikonlee 版の OpenAPI は本家 v6.3.37 のほぼ完全な上位互換。** golden master として扱う場合の注意は「公式の配布物ではない」点と、上記 3.1 の追加分が SaaS 版の実挙動と一致するか未確認な点に限られる。

## 4. バックエンドのコード差分

- ファイル数: backend 配下 本家 259 → aikonlee 版 280
- JS 総行数: 59,308 行 → 61,241 行（+1,933 行）
- 差分のあるファイル: **120 件**。変更の集中箇所は deviceLogic（20件）、services（14件）、models（14件）、routes（10件）、utils（8件）の順。

### 4.1 追加された主なファイル

- `backend/services/LinkMonitorsService.js`（Link Monitors のサービス層）
- `backend/models/linkMonitors.js`、`backend/models/deviceStatus.js`
- `backend/services/tests/`（サービス層のテスト）
- `backend/routes/interfaces-routing.js`、`backend/routes/public.js`

### 4.2 削除された旧 routes（7件）とマウントの変更

aikonlee 版は旧来の routes ファイルを整理している:

- 削除: `billingdetails.js`、`deviceQueue.js`、`devices.js`、`members.js`、`notifications.js`、`tokens.js`、`wrapper.js`（本家ではファイルが残存。ただし本家でも expressserver のマウントは大半が無効化されていた）
- expressserver.js の require 変更: `routes/deviceQueue` と `routes/devices` が消え、`routes/interfaces-routing`、`routes/organizations`、`routes/public`、`routes/tunnels` が追加

### 4.3 変わっていないもの

- MongoDB（mongoose）＋ Redis ＋ kue という構成要素そのもの（バージョンは上がったが採用技術は不変）
- `backend/api/` のファイル構成（openapi.yaml 1 本のみ、中身の差分は §3 のとおり）
- `client/`、`vpnportal/` は両者とも git submodule で、どちらのチェックアウトでも中身は空

## 5. フロントエンドの同梱

aikonlee 版のみ `frontend/`（129 ファイル）を同梱する。本家には存在しない。

- パッケージ名 `opensource-opennetworking`、**React ^18.3.1**、react-router-dom ^7.18.5、axios ^1.21.1
- スクリプト: start / build / preview / test / lint / audit
- 本家の管理 UI は `client/` submodule 側（非公開寄り）にあるため、aikonlee 版の frontend は「公開された管理 UI の代替実装」という位置づけになる

## 6. リポジトリ運営まわり

aikonlee 版で追加されたもの: `.github/`（GitHub 用 CI 等）、`SECURITY.md`、`.nvmrc`。本家側の運営ファイル（`.gitlab-ci.yml` 等）は aikonlee 版にも残っている。

## 7. reflexion への含意

1. **golden master 候補としての適性**: OpenAPI が本家の上位互換であることが構造比較で裏付けられた。Phase 1 で golden master を確定する際は、本家同梱版を正とし、aikonlee 版の追加分（§3.1）は「SaaS 側の後継機能」として別枠で採否を決めるのが安全。
2. **ベース化の可否**: Node 22＋依存更新で延命はされているが、MongoDB／Redis／kue の構成と Node.js 自体が残るため、reflexion の主目的（セキュリティ維持負担の軽減、SSPL 回避）には合わない。従来どおり「参考実装・golden master の突き合わせ対象」としての利用が妥当。
3. **Phase 2.5（デザイン）の参考**: 同梱 React frontend は公式 UI の情報設計を推測する材料になる（ただし PLAN の決定どおり、仕様の根拠は OpenAPI と本家 Backend の実挙動に置き、React 実装そのものは根拠にしない）。
