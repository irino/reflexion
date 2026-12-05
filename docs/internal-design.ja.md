# reflexion 内部設計

コンポーネントごとの内部を要約レベルで記述します。モジュール
構成、要となる決定、完全な仕様がどこにあるかです。外部の契約は
`architecture.md` にあります。詳細設計の大半を担う文書は2つで、
全体を通じて参照します。`docs/edge/phase5/phase5-design.md`
（Phase 5 エージ設計 — 変換層、sync／適用層、プレーン選択）と
`docs/edge/phase5/phase5-multilink-node-design.md`
（multilink ノード）です。プロジェクトの履歴と日々の決定は
メンテナのジャーナル（`PLAN.md`）にあり、意図的にこの
リポジトリには含まれません。

## 1. backend（`backend/`、Apache-2.0）

axum サービスで、モジュールは一握りです。

- `app.rs` — ルータ: 全 Northbound ルート、ログイン／登録／
  確認のハンドラ、レスポンス整形層（`Refresh-JWT` ヘッダと
  ページネーションカウンタは、Node バックエンドの
  `routes/cors.js` と同じく CORS で公開され、ブラウザ
  クライアントがローテーションしたトークンを読めます）。
- `resources.rs` / `generic.rs` — リソースコレクション
  （アカウント、組織、メンバー、トークン、デバイス、
  トンネル、ラベル、ポリシーなど）。大半のコレクションは
  共通の汎用ドキュメント機構を共有し、サーバ側の挙動を持つ
  もの（組織作成、アカウント／組織選択、デバイス一覧）は
  専用ハンドラを持ちます。
- `device_api.rs` — デバイス向けの半分: 登録
  （`POST /api/connect/register`）、WebSocket チャネル
  （接続レジストリ、`ok === 1` の厳密比較によるジョブ
  ディスパッチ、統計ポーリング）、エージェント応答の圧縮
  フレームのデコード。
- `store.rs` — 2つの型付き sqlx プール（`PgPool` /
  `SqlitePool`。`AnyPool` は使わない）に対する単一の
  `Store` enum。ドキュメントは、抽出したキー列（id、ログイン
  名、アカウントへのリンク、ユーザ状態）と JSON ペイロード
  列1つで保存します — PostgreSQL では JSONB、SQLite では
  TEXT — MongoDB の形状を写したものです。方言差は印を付けた
  箇所に閉じ込められています。DDL のペイロード列型と、
  プレースホルダのスタイルで、PostgreSQL のペイロード書き
  込みは `$n::jsonb` でバインドする（text バインドは暗黙
  変換されない）という要の詳細を含みます。
- `config.rs` — `configs.js` 互換ローダ: Node のキー名、
  JSON オーバーレイ（`REFLEXION_CONFIG`、プロファイルは
  `NODE_ENV` で選択）、専用エイリアス + 一般の
  UPPER_SNAKE_CASE 規則による環境変数の上書き。既定値は公式と
  fork の和集合で、fork が勝ちます — fork が基準版のためです。
- `auth.rs` — `userTokenSecretKey` で署名する HS256 JWT。
  API が Bearer として受け付けるトークンと `Refresh-JWT` で
  返るトークンは同じ仕組みで、ローテーションはログイン時と
  アカウント／組織選択時に起きます。
- `captcha.rs` / `mail.rs` — fork の fail-closed 意味論
  （有効 + キー空なら全て拒否）を持つ Turnstile 検証と、
  確認メール用 SMTP メーラ（送信元の既定は、fork 自身の
  ドメインではなく RFC 2606 のアドレスを意図的に使います）。

このリストの癖を含む認証挙動は、両方の Node バックエンドに
対して先に実測しました: `docs/auth-verification.md`。
ハンドラが実装する契約はゴールデンマスターで、
`tests/contract.rs` と `tests/agent_e2e.rs`（実エージェントを
実バックエンドに対してインプロセスで動かす end-to-end）が
それを保持します。

## 2. api-client（`api-client/`、Apache-2.0）

**手書きです。生成コードも再生成ステップもありません。**
これは根拠に基づく意図的な決定です。Phase 1b のスパイク
（`reference/api-client-spike/FINDINGS.md` に記録）は、標準の
生成器（progenitor、typify）が公開されたままのゴールデン
マスターで失敗することを示しました —
`operationId` の欠落、`_id`/`id` の衝突、YAML に汚染された
列挙、proc-macro のパニック — そしてコンパイルできた箇所でも
数万行を生成し、その形状が実測したバックエンド挙動と合い
ませんでした。

- `models.rs` — ワイヤ型。フロントエンドのモデル（両方の実
  バックエンドに対して検証済み）を写しています。許容的な
  `Option` 項目、`_id` から `id` への改名、バックエンドが
  検証の権威である箇所では素の `String`。各型の doc コメント
  は写したゴールデンマスターのスキーマ名を記し、単体テストが
  正確なワイヤ形状を固定します。
- `client.rs` / `error.rs` — トランスポート。ログイン時に
  `Refresh-JWT` ヘッダから JWT を保存し、どのレスポンスから
  でもローテーションを採用し、**空の `Refresh-JWT` 値は無視
  します**（Node の認証ミドルウェアはローテーションしない
  ときにヘッダを空に設定します。採用するとセッションが消え
  ます）。空の 2xx ボディは JSON `null` としてデコードし、
  バックエンドのエラーはバックエンド自身の `error` テキスト
  を持つ `ApiError::Http { status, message }` として表面化
  します。

現在のスコープは認証表面 + 認証付き読み取り1つ
（`list_devices`）で、モデルとトランスポートが再利用可能な
部分です。

## 3. frontend（`frontend/`、Apache-2.0）

Dioxus アプリケーションで、最初の仕事は **基準クライアント**
であることでした。Rust バックエンドが存在する前に Node
バックエンドに対して作られ、バックエンドが後に合わせなけ
ればならなかった実挙動を固定しました（`frontend/README.md`
の "Backend behaviour this client relies on" 一覧 —
`Refresh-JWT` ヘッダ、空ヘッダの罠、平坦化された
`user__name` 形式のメンバー項目、defaultOrg の 500、自らの
検証に失敗するいくつかの上流エンドポイント — を参照）。

- ナビゲーションはルータではなくインメモリの状態です。
  スタイルは単一の依存なしスタイルシート
  （`assets/main.css`）でバイナリにコンパイルされるため、
  Web とデスクトップのビルドが外部リクエストなしに同一に
  描画されます。
- セッションは Web ビルドではブラウザのローカルストレージに
  保持され、ローテーションした JWT を採用し、401 でログイン
  フォームに戻ります。
- リソース画面は2層に分かれます。完全にモデル化された画面
  （デバイス、組織、トークン、メンバー、トンネル、パス
  ラベル、アカウント、通知）と、名前付きで raw JSON 詳細
  ビューを持つ緩い型のコレクション（パス選択と QoS の
  ポリシー、ファイアウォール、IPsec ピア、アプリケーション
  識別、VRRP グループ、ジョブ、アプリストア、請求書）。
  後者は見落としではなく意図的な段階付けで、これらの
  リソースの正の形状はゴールデンマスターです。

## 4. agent（`edge/agent/`、AGPL-3.0-or-later）

エージェントは単一バイナリで、モジュールはプロトコル／
変換／適用の継ぎ目で分かれます。

- `main.rs` — CLI（`register`、`run`、`status`、`rollback`、
  `plan`、`ui`）と手書きのオプションパーサ。全般の
  `--state-dir` / `--machine-name`。
- `config.rs` — `AgentConfig` と永続化される `Identity`
  （`machine-id` ファイル、モード 0600 の `identity.json`）。
- `client.rs` — 登録とチャネルループ: ハンドシェイクの
  ヘッダ（`User-Agent`、ブローカー自身の origin に設定した
  `Origin`）、再接続は `main.rs` の `run` のバックオフ
  ループが担い、ジョブディスパッチ（`sync-device`、
  `get-device-stats`、`get-router-stats`）。登録は現在
  プレースホルダのインタフェースエントリを送ります。実
  インタフェースの検出はまだ入っていません。
- `sysinfo.rs` — ローカル Web UI のためのホスト事実収集。
  プローブ層（`/proc` と `/sys` のファイル読み、および
  `systemctl`／`ip -json addr`／`df`／`journalctl` のサブプロセス —
  エージェントが既に使っている仕組み）と、純粋な評価層に
  分かれます。評価層はシステムチェッカーのしきい値
  （flexiWAN のシステム要件）、パーサ群、インタフェース
  一覧の統合（`/sys/class/net` のリンク情報 + `ip` の
  アドレス）、netplan 編集モデルです。UI のインタフェース
  編集は状態ディレクトリの JSON（`ui-interfaces.json`）に
  保持し、`/etc/netplan/60-reflexion-ui.yaml` へ丸ごと
  描き直します。エッジのプレイブックは netplan を管理
  しないため、このファイルの所有者は UI です（タイム
  スタンプ付きバックアップ、`apply` 前の `netplan generate`
  ゲート、失敗時の復元）。
- `ui.rs` — ローカル Web UI（`reflexion-agent ui`）。原典
  flexiEdge の :8080 設定 UI の相当物です。登録状態とは
  独立した常駐モードです（初期設定が目的なので、`run` が
  未登録で起動を拒むのとは対照的）。tokio 上の手書き
  HTTP/1.1 サーバで、サーバ描画のページをバイナリに埋め
  込みます — Web フレームワークもフロントエンドのビルドも
  ありません。見た目は原典のデザイン言語（濃紺のサイド
  バー、白いトップバー、淡いミント色の背景、白いカード、
  オレンジの主要ボタン、ピル型の状態バッジ）を1つの埋め
  込みスタイルシートで再現し、ブランディングは reflexion
  独自のものです。ページは Home（デバイス情報: 版数、
  デバイス ID、登録状態、サービス状態）、System Checker
  （`/checker`、読み取り専用。原典と違い自動修復なし）、
  Interfaces（`sysinfo` による実一覧と、root 実行時の
  静的 IPv4 編集）、Settings（登録状態と、CLI と同じ
  コードパスである `client::register` を通じて登録する
  フォーム）、Troubleshoot（`sysinfo::journal` による
  エージェント各ユニットのジャーナルと、ジャーナル・
  チェッカー結果・インタフェース一覧・版数から組み立てる
  `.tar.gz` のログアーカイブ — 既存の flate2 依存の上に
  手書きした ustar ライタで生成し、identity、UI パス
  ワード、トークンは決して読み込みません）、Advanced
  （ホワイトリスト式のサービス再起動表と危険ゾーン:
  適用済み設定ファイルのクリア、および identity＋適用
  状態のリセット。どちらも POST 確認ページを挟みます）
  です。認証／bind モデル: 管理パスワード
  （`REFLEXION_UI_PASSWORD` か状態ファイル `ui-password`）
  がある場合は `/login` にフォームログイン（ユーザ
  `admin`）を出し、セッションはサーバ側で保持します
  （ランダムトークン、HttpOnly＋SameSite=Strict クッキー、
  有効期間12時間、ログアウトで無効化）。未認証のリクエスト
  は `/login` へリダイレクトし、bind 先は自由です。
  パスワードがない場合は bind はループバックに強制され、
  ログインの壁も省きます — 非ループバックで無認証に晒す
  ことは決してしません。平文 HTTP のみで、TLS は管理
  セグメント上の設定ツールの範囲外としています。
- `protocol.rs` — フレームエンベロープと原典エージェントの
  応答パッケージング: zlib+base64、`compressed: 1`、
  8192文字の `chunk`/`lastChunk` 分割、それと対のデコード。
- `edge.rs` — **変換層**: リクエストセット + dev_id →
  インタフェース名リゾルバマップ から `EdgePlan` への純粋
  関数。決定的で副作用がなく、全体として定義されます。
  未知の動詞は変換全体を失敗させます。1回のパスでプレーン
  別の変種を描きます（FRR テキストか zebra-rs YAML、VPP
  セクションかカーネルのホストコマンド）。カーネル系の
  トンネル／NAT／ファイアウォールの描画（VXLAN、
  VPP の綴りから変換した算法名での GRE + xfrm、nftables
  テーブル1つ）と multilink のグループ構造を含みます。
  設計: phase5-design.md の §4–5、11.7、12。
- `sync.rs` — **sync エンジン** と `PlanTarget` トレイト
  （「何を適用するか」と「適用せよ」の継ぎ目）:
  `interface_names`（ターゲット経由の解決）、`apply_full`、
  `apply_delta`、加えて multilink のフック
  （`multilink_state`、`router_stats`）。エンジンは
  `architecture.md` §4 の diff / full sync / ロールバックの
  はしごを実装し、適用済み状態のプレーン／データプレーンが
  異なれば full sync を強制します。`FileTarget` は同梱の
  ターゲットで、結果のプランを `plan-current.txt` として
  永続化し（stage + fsync + rename）、名前はプレースホルダ
  規則で解決します — 物理ターゲットが差し込む継ぎ目です。
- `applier.rs` — 状態ディレクトリを共有する2つのもの。
  CLI の背後にあるトランザクション設定ストア
  （`current.json` / `previous.json` / `staging.json`。
  stage → 検証 → 原子的な交換、前版は `rollback` 用に保持）
  と、`AppliedState`（`applied.json`）: 最後に適用した
  リクエストセット、そのプラン、failed フラグ、multilink
  レジストリです。
- `multilink.rs` — D5 の multilink ターゲット: ラベル
  レジストリ（次節）と `MultilinkTarget`。実 `PlanTarget`
  で、プランの multilink 行に対してプラグインを、
  `fwabf.rs` の fwabf トランスポート（バイナリ API が主。
  CLI トランスポートは bring-up 用で、この VPP ビルドでは
  ACL を作成できず、その旨を返す）経由で収束させます。
  インタフェース解決は `vppapi.rs` の VPP API クライアント
  経由です。attach 集合は設計の §2.3 に従いプランの
  インタフェースインベントリから計算します。
- `examples/multilink_live.rs` — D5 を、稼働中の VPP に
  対してエージェント自身のコード経路で検証するために使った
  実地ハーネス。

## 5. ラベルレジストリ（`edge/agent/src/multilink.rs` 内）

原典 `FwMultilink` の台帳の移植です。参照カウントと空き
プール付きの ラベル名 → u8 ID 割り当て（新規 ID は小さい順、
解放された ID はプールの先頭に戻って最初に再利用される。
未知の名前の解放とプール枯渇はエラー）。リンクはプランキー
で、ポリシーは管理側ルール ID で記録され、
`acl_index → rule id` と `policy_id → rule id` の両方の
結合を持ちます（プラグインのポリシーダンプは `acl_index` を
運ばないため、統計はポリシー ID 経由で結合します）。状態
全体が `AppliedState.multilink` の中に永続化されるため、
再起動後も ID 割り当てが安定します。

## 6. ml-core（`edge/ml-core/`、AGPL-3.0-or-later）

VPP 非依存の multilink エンジンです。テーブルと判定
アルゴリズムで、VPP 依存はなく、単体テストで完全に検証
されます（19件）。

- テーブル: リンク（ラベル ID 集合、next hop、インタフェース
  index、設定順）、ポリシー（グループごとの `GroupOrder` —
  Priority / LoadBalancing / LinkQuality — を持つグループ
  列に、fallback、デフォルト経路 override フラグ、サービス
  クラスプロファイル名を加えたもの）、attach 集合、
  インタフェースごとの品質入力、§2.5 のカウンタ。
- `Engine::decide` は ACL 照合結果と FIB の帰結をプラグイン
  から受け取ります（プラグインがパケット処理、acl
  プラグインの照会、FIB 照会を担う）。返る判定は、リンク
  経由の転送（プラグインがそのリンクの load-balance DPO を
  課す）、宛先での通過、または破棄で、数えながら進みます。
- 品質: 閾値適格のみ。要件プロファイルの既定は G.1010 由来
  の表（設計 §9.3）で、実行時に差し替え可能です
  （`set_requirement` / `replace_requirements`）。適格は
  （ポリシー、リンク）ごとにヒステリシスでフィルタされ、
  初回評価は即時反映、後の反転には
  `HYSTERESIS_EVALUATIONS`（3）回の連続サンプルが必要です。
  リンク削除はそのヒステリシス状態を消去します。リンク
  index がずれるためです。

完全な意味論は multilink 設計の §2、§3、§9 です。

## 7. vpp-plugin-multilink（`edge/vpp-plugin-multilink/`、AGPL-3.0-or-later）

`reflexion-fwabf` プラグインで、`vpp-plugin` クレート
（0.3.0）を使い `ml-core` の上に構築します。

- **ノード**: `ip4-unicast` feature arc 上の ABF の位置
  （`ip4-lookup` の前）に登録されます。ポリシーをインタ
  フェースに attach するとそこで feature が有効になり、
  最後の1つを detach すると無効になります。パケット経路は
  手書きのフレームウォーカ（`src/datapath.rs`）です —
  クレートの汎用 feature ウォーカは DPO の next ノードへ
  enqueue できず、ABF 方式の課しにはそれが必要です。
- **パケットごと**: attach したポリシーを attach 優先度順に、
  acl プラグイン経由で ACL 照合し、最初の一致が勝ちます。
  ノード自身の FIB 照会がデフォルト経路ゲートを駆動し、
  `ml-core` が判定し、選ばれたリンクの load-balance DPO
  （リンク追加時に一度だけ構築）が課されます。
- **C シム**（`src/shim.c`）: クレートの bindgen 表面が
  覆わないものを橋渡しします — acl プラグインのメソッド
  テーブル（`vlib_get_plugin_symbol` 経由）、FIB 照会と
  出口の解決、インタフェース状態、リンクごとの DPO 構築
  （`dpo_copy()` が寄与した DPO をピンします。`dpo_lock()`
  は 27.02 の libvnet から輸出されていません）。
- **制御表面**: fwabf CLI（`link`、`policy`、`attach ip4`、
  `quality`、`quality-requirements`、`show fwabf …`）と
  バイナリ API（`reflexion_fwabf.api`: 制御メッセージ +
  統計 dump/reset）が、`ml-core` エンジンに対する単一の
  制御実装を共有します。プラグインの状態はデータ経路で
  フレームに1回取る単一 mutex の背後にあります — 設計の
  ワーカーごとのシャーディングに対する、記録された簡略化
  です（設計 §4、D3 ノート）。
- **ビルド**: ツリー内のビルドはピン留めした VPP **27.02**
  daily が対象で、D4 前のツリーは **26.06** に対してビルド
  します。27.02 の非互換3件は vendored クレートの外側か
  内側で橋渡しされ（削除された `vlibmemory`、vendored
  `vpp-plugin` の署名変更、vendored `vpp-plugin-api-gen`
  の構造体変更）、それぞれ vendored コピーの
  `REFLEXION-PATCH.md` とこのクレートの README に文書化
  されています。D5 の堅牢性の所見1件が設計に記録されて
  います。vendored api-gen のディスパッチは長さ検証の前に
  受信バッファをキャストするため、エージェントのクライ
  アントは常に生成サイズちょうどでメッセージを送ります。

検証の状態と残るハードウェア作業は、このクレートの README と
multilink 設計のステータス行にあります。
