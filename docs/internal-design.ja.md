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
- `openapi.rs` — utoipa でハンドラから生成する Backend 自身の
  OpenAPI ドキュメント（BE-03。本節の末尾参照）。
- `store.rs` — 2つの型付き sqlx プール（`PgPool` /
  `SqlitePool`。`AnyPool` は使わない）に対する単一の
  `Store` enum。ドキュメントは、抽出したキー列（id、ログイン
  名、アカウントへのリンク、ユーザ状態）と JSON ペイロード
  列1つで保存します — PostgreSQL では JSONB、SQLite では
  TEXT — MongoDB の形状を写したものです。方言差は印を付けた
  箇所に閉じ込められています。DDL のペイロード列型と、
  プレースホルダのスタイルで、PostgreSQL のペイロード書き
  込みは `$n::jsonb` でバインドする（text バインドは暗黙
  変換されない）という要の詳細を含みます。SQLite 形態は
  単体配備であり、接続時に無ければデータベースファイルを作成
  し、WAL ジャーナリングを選びます（BE-05）。初回起動に
  事前作成ファイルは不要で、ユーザーガイドのオンライン
  バックアップ手順はバックエンド稼働中に一貫した
  `VACUUM INTO` コピーを取れます。
  `examples/load_harness.rs` は
  `docs/sqlite-standalone.ja.md` の根拠となる再実行可能な
  フリート規模測定です（`--all-targets` でコンパイルされ、
  テストゲートでは実行されません）。統計ポーリングが
  デバイスの統計ドキュメント全体を書き換えるため、各
  ドキュメントを保持上限までシードし、定期ポーリングは
  `statsPollPeriod` 設定キー（fork のキー、既定30秒）で
  止めてラウンドを決定的にします。
- `config.rs` — `configs.js` 互換ローダ: Node のキー名、
  JSON オーバーレイ（`REFLEXION_CONFIG`、プロファイルは
  `NODE_ENV` で選択）、専用エイリアス + 一般の
  UPPER_SNAKE_CASE 規則による環境変数の上書き。既定値は公式と
  fork の和集合で、fork が勝ちます — fork が基準版のためです。
- `secrets.rs` — ローダに対する OP-06 の起動時堅牢化:
  明示的に設定されたプレースホルダのトークン秘密鍵は起動を
  拒否し（唯一の回避は専用フラグ
  `ALLOW_DEVELOPMENT_SECRETS`）、未設定の秘密鍵は OS の
  乱数生成器から生成してデータベースの隣にモード 0600 で
  永続化します（環境変数とオーバーレイの値が優先し、両方の
  秘密鍵が供給されていればファイルには触れません）。
  group/other が読める秘密鍵ファイルは黙って締めずに拒否
  します。前任キー用スロット（`USER_SECRET_KEY_PREVIOUS` /
  `DEVICE_SECRET_KEY_PREVIOUS`）はローテーション中に検証
  対象となり、署名は現行の秘密鍵を使います。ローダは
  プレースホルダの区別のために明示設定されたキーを追跡し、
  その `Debug` 表示は秘密鍵の値を伏せます。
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

Backend は自身の OpenAPI ドキュメントも生成します
（utoipa、`src/openapi.rs`。コミット済み成果物は
`backend/openapi.json`、再生成は `cargo run --bin
gen-openapi -- openapi.json`）し、`tests/openapi_diff.rs` が
CI で golden master と diff します（BE-03、PLAN §6 step 2 の
仕組み）。diff は構造的で、オペレーション集合は golden master
（および `app.rs` のリテラルなルータ）と一致しなければならず、
注釈付きの表面についてはリクエスト／レスポンスのスキーマ形状と
成功ステータスが一致しなければなりません。注釈付きの表面とは、
実在する Rust 型がある場所 — 認証ハンドラ、型付きの作成／選択
ボディ、デバイス登録、`openapi.rs` で DTO としてモデル化した
固定形状のレスポンス — です。それ以外は、ハンドラがスキーマレスな
JSON ペイロードをやり取りするドキュメント・オペレーションであり、
生成ドキュメントには意図的に空（自由形式）のスキーマで載せ、
diff はパスとメソッドだけを比較します — 型が証明しない精度は
主張しません。注釈付き表面の形状乖離はすべて
`backend/openapi-deviations.yaml` に理由付きで記録されます。
`deliberate` は実測または設計どおりの Backend 契約（必須性は型で
なくバリデーションコードで強制される、記録済みの
`docs/api-client-coverage.md` の不一致、golden master が宣言して
いないレスポンスボディ等）で、`undecided`（現在はメンバー招待の
リクエスト形状の1件）は本人の判断事項であり、テスト実行で表示され
`docs/golden-master-decisions.md` にも載ります。記録のない乖離と、
古くなった記録は、どちらも diff で落ちます。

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

- `models/` — ワイヤ型。フロントエンドのモデル（両方の実
  バックエンドに対して検証済み）を写しています。許容的な
  `Option` 項目、`_id` から `id` への改名、バックエンドが
  検証の権威である箇所では素の `String`。各型の doc コメント
  は写したゴールデンマスターのスキーマ名を記し、単体テストが
  正確なワイヤ形状を固定します。型はリソースグループごとに
  1モジュールに置き、複数のリソースが埋め込むスキーマは
  所有するリソースのモジュールに1回だけ定義します。
- `client/` / `error.rs` — トランスポートとエンドポイント
  メソッド（`models/` と対になるリソースグループごとの
  モジュール）。ログイン時に `Refresh-JWT` ヘッダから JWT を
  保存し、どのレスポンスからでもローテーションを採用し、
  **空の `Refresh-JWT` 値は無視します**（Node の認証ミドル
  ウェアはローテーションしないときにヘッダを空に設定します。
  採用するとセッションが消えます）。空の 2xx ボディは JSON
  `null` としてデコードし、バックエンドのエラーはバック
  エンド自身の `error` テキストを持つ
  `ApiError::Http { status, message }` として表面化します。

カバー範囲は完全です。ゴールデンマスターの全155操作に
クライアントのメソッドがあります（BE-02、パッチ26）。
操作ごとのチェックリスト（操作ごとの型付けと、Rust
バックエンドの実測挙動がゴールデンマスターと食い違う箇所
の全リスト）は `docs/api-client-coverage.md` です。
ゴールデンマスターが自由形式のままにしているボディは、
型を発明せず `serde_json::Value` で通し、そこでは
「untyped-by-spec」と印を付けています。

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
  ラベル、アカウント、通知）と、名前付き一覧＋フィールド単位
  エディタ（`frontend/src/editor.rs`、FE-02）を持つ緩い型の
  コレクション（パス選択と QoS のポリシー、ファイアウォール、
  IPsec ピア、アプリケーション識別、VRRP グループ、ジョブ、
  アプリストア、請求書）。モデル化するフィールド（名前、
  スカラー型、enum 値、必須マーカー）はゴールデンマスター
  由来で、これらのリソースの正の形状は引き続きゴールデン
  マスターです。編集は取得したドキュメントの複製（ドラフト）
  に対して行い、コントロールは自らがモデル化するパスだけを
  書き換えるため、エディタがモデル化しないフィールドは編集の
  往復でそのまま保持されます（これらのコレクションの大半で
  バックエンドは寛容な汎用 CRUD であり、未モデルフィールドの
  喪失はデータ損失です）。ゴールデンマスター自体が自由形式と
  宣言する部分木（QoS の `outbound`／`inbound`、ML／
  ファイアウォールの `classification`、購入済みアプリの
  `configuration`、ジョブのペイロード）は構造化フォーム内の
  JSON として編集し、raw JSON のドキュメント表示も高度な
  フォールバックとして残ります。書き込みエンドポイントの無い
  コレクション（ジョブ、アプリストアのカタログ、請求書）は
  同じフォームを読み取り専用で出し、カタログには購入も
  付けます。検証はバックエンドの受理より厳しくしません。
  必須マーカーは表示しますが保存は常時試み、バックエンドの
  エラーはそのまま出します。
- 管理ダッシュボード（FE-05）は既存の読み取りだけを使う
  3画面です。ネットワーク接続性（デバイス文書＋トンネル
  一覧。リンクモニタのインタフェース毎 `internetAccess` は
  報告がある場合に表示）、世界地図（デバイスの `coords` を
  自己完結の正距円筒座標プロットに描画。タイルサービスも
  海岸線データセットも使わないため、経緯線とマーカーの
  正直なプロットであり、有効な座標の無いデバイスは一覧に
  出します）、トラフィック PPS/BPS（デバイス毎の保存統計
  系列をクライアント側で集計し、インライン SVG のレート
  チャートに描画。backend の `rx_bps`／`tx_bps` は
  バイトレートなので B/s と表示します）。投影・集計・
  ダウンサンプリング・軸スケーリングは
  `frontend/src/dashboard.rs` の純粋関数で、ホストで
  ユニットテストしています。ヒーリング状態は表示しません。
  agent の統計エントリに載りますが、backend の保存統計
  変換が保持しないため、API の読み取りには現れません。
  api-client にはダッシュボードが実際に必要とする2形状
  （`Device.coords` と `DeviceStatistics` 行のレート
  フィールド）を追加しました。

## 4. agent（`edge/agent/`、AGPL-3.0-or-later）

エージェントは単一バイナリで、モジュールはプロトコル／
変換／適用の継ぎ目で分かれます。

- `main.rs` — CLI のエントリポイントとディスパッチャ
  （`register`、`run`/`daemon`、`start`、`stop`、`reset`、
  `show`、`dump`、`cli`、`simulate`、`configure`、`status`、
  `rollback`、`plan`、`ui`、`version`）。全般の
  `--state-dir` / `--machine-name`。オプションパーサと
  fwagent 互換ハンドラは `cli.rs` にあります。
- `cli.rs` — 全サブコマンド共通の引数パーサ（原典の
  アンダースコア表記のオプション名を kebab-case に正規化。
  短いオプションは原典の文字を踏襲し、束ねられます）と、
  fwagent 互換コマンドのハンドラ（`start`、`stop`、
  `reset`、`show`、`dump`、`cli`、`configure`、`version`
  テーブル）。各ハンドラは（終了コード、出力）を返すため
  テストで両方を検証できます。設定シグネチャ用の自己完結
  SHA-256（FIPS 180-4、既知応答テスト付き）もここにあり
  ます — 依存セットにハッシュクレートはありません。
- `control.rs` — 永続状態へのローカル制御。CLI と Web UI
  の Advanced ページで共有します: 適用済み状態のクリア、
  デバイスリセット、チャネルループがポーリングする接続
  停止フラグ（`stop`/`start` の仕組み）、UI の netplan
  編集ストア内の PPPoE クリア、データプレーンサービスの
  開始／停止。
- `dump.rs` — サポートアーカイブ（原典の `fwdump`）:
  手書きの ustar ライタと既存の flate2 依存による gzip、
  そして構造的に秘匿が保証されるメンバー収集（下記の
  対応表を参照）。UI のログダウンロードと
  `reflexion-agent dump` で共有します。
- `simulate.rs` — ロードシミュレータ:
  `<state-dir>/simulate/` 配下に永続化される疑似デバイス
  のレジストリ。各デバイスは独自の machine id、登録、
  ファイルターゲットの sync エンジンを持ち、中断される
  まで接続を保持します。
- `config.rs` — `AgentConfig` と永続化される `Identity`
  （`machine-id` ファイル、モード 0600 の `identity.json`）。
- `client.rs` — 登録とチャネルループ: ハンドシェイクの
  ヘッダ（`User-Agent`、ブローカー自身の origin に設定した
  `Origin`）、再接続は `main.rs` の `run` のバックオフ
  ループが担い、ジョブディスパッチ（`sync-device`、
  `get-device-stats`、`get-router-stats`）。ループは
  接続停止フラグ（`control.rs`）も毎秒ポーリングし、
  現れたらチャネルを落とします — これが `stop` の仕組み
  です。登録はホストの実インタフェース一覧を送ります:
  `sysinfo` が各インタフェースの devId を正規化済み sysfs
  パスから導出します（PCI は `pci:DDDD:BB:SS.FF`、ファン
  クションは16進2桁へゼロ埋め。USB は
  `usb:usb<N>/<port>/<port>:<c>.<i>`。PCI 親の上の
  `<parent>.<tag>` 名には名前ベースの VLAN 形式
  `vlan.<tag>.<親 devId>`）。登録は使えるインタフェース
  （loopback と devId のないものは除外、devId の重複は
  削除）をドライバ・MAC・MTU・リンク状態・アドレス付きで
  報告し、アドレスから `ip_list` も組み立てます。使える
  インタフェースが1つもないホストはプレースホルダの組と
  stderr への警告で登録します（一覧を水増しはしません）。
  `get-device-info` と `get-device-stats` も呼び出し毎に
  同じ一覧を再検出し、同じインタフェースを報告します
  （フォールバック時はプレースホルダの組）。既知の制約:
  登録ではゲートウェイを送らないため、バックエンドは
  報告されたインタフェースをすべて LAN と分類します。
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
  （`/checker`、`sysinfo::evaluate` が要件チェックを評価。
  パッチ53以降、安全に直せる行には POST 確認ページを挟む
  行単位の自動修復がある — `vm.nr_hugepages` を実行時に
  1024 へ引き上げる（`vpp` サービス実行中は保留する。
  実行中の VPP はページを起動時にしか取らないため）、
  および inactive／failed のプローブ対象ユニット
  （`vpp`／`frr`／`zebra-rs`／`reflexion-agent`）の起動。
  修復は収集した事実から `evaluate` が決め、root が必要で、
  運用者の明示的な確認操作でのみ実行され、実行後はその行を
  再評価して新しい判定を報告する。それ以外は助言のみ:
  パッケージ操作、ネットワークや NIC の変更、再起動が
  必要なものは行わない）、
  Interfaces（`sysinfo` による実一覧と、root 実行時の
  静的 IPv4 編集）、Settings（登録状態と、CLI と同じ
  コードパスである `client::register` を通じて登録する
  フォーム）、Troubleshoot（`sysinfo::journal` による
  エージェント各ユニットのジャーナルと、`dump.rs` が
  組み立てる `.tar.gz` のログアーカイブ — identity、UI
  パスワード、トークンは決して読み込みません）、Advanced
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
  ことは決してしません。転送（AG-04）: 既定は平文 HTTP
  です。HTTPS 証明書ペア（`--https-cert`／`--https-cert-key`
  フラグ、または `REFLEXION_UI_HTTPS_CERT`／
  `REFLEXION_UI_HTTPS_CERT_KEY` 環境変数）を設定すると、
  同じ単一ポートが HTTPS になります。TLS は rustls
  （プロバイダは Backend と同じく `ring` に固定）で終端し、
  内側の手書き HTTP/1.1 処理は不変です。三態は Backend の
  `httpsCert`／`httpsCertKey` 方式と同じで、両方未設定なら
  平文のみ（起動ログに明記）、両方設定され読み込めれば
  HTTPS、片方のみ・読み込み不能・ペア不一致ならファイル名
  を挙げて起動失敗です。Backend 側の対応物はリスナ2つと
  HTTP→HTTPS リダイレクトですが、UI はポートが1つなので、
  ペア設定中はそのポートは TLS のみを話します（平文の
  併用もリダイレクトもありません）。TLS 有効時は
  セッションクッキーに `Secure` が付きます。TLS は上記の
  bind 規則とは直交で、パスワードなし＋ペアありでも
  ループバック限定のまま HTTPS になります。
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
- `defaultroute.rs` — WAN デフォルト経路候補モデル
  （F60）：候補導出の入力、runtime overlay
  （`default-route-runtime.json`：link-monitor 判定・
  carrier・学習 gateway）、実効 metric 順位付け
  （carrier 除外、2,000,000,000 ウォーターマーク、
  同 metric ECMP）、プレーン毎の純描画（VPP path
  preference 順位、kernel 転送用 table 199 の経路／
  rule、zebra-rs 勝利グループ entry）。変換層
  （`edge.rs`）が候補を導出し、実ターゲットが収束
  させます（VPP は agent 自身の FIB source で
  `vppgen.rs` の route-v2 バイナリAPIによる直接 FIB、
  kernel は table／rule、cradle は `cradleml.rs` の
  文書マージ）。観測者は `linkmonitor.rs` で overlay
  のみを書き、sync engine へ再収束を要求します。
  パッチ191以降、その要求はリクエストセット diff では
  なく専用の runtime 再収束（`reconverage_runtime` が
  適用済みプランをターゲットロック下で
  `converge_runtime` へ渡す。失敗・プレーン跨ぎ状態は
  通常の full sync へ格上げ）で走ります。第25弾では
  diff の空 Noop が overlay 変化を吸収していました
  （F61）。候補 carrier は linux-cp tap ではなく 第27弾で F65・F67・プレーン切替残留は PASS、F66 cradle `fwd` VRF は PARTIAL（IPv4 PASS、IPv6 は新規 F68 で FAIL）。第28弾では冷状態 ND が再び FAIL（F68 継続、IPv4 PASS、管理デフォルト不変。flower は描画済みだが pref1 カウンタは冷状態 NS 12発で不増、WAN 放出・NA なし。脚3・4は停止条件で未実施）し、新規 F69（2回目以降の apply が全て ingress／clsact の tc teardown 名前不一致で502、撤回含む。パッチ201でコード修正済み）が出ました。順序切り分けでは、cradle TC は clsact filter ではなく tcx link attach（aya 0.14 が kernel >= 6.6 で tcx を自動選択）で、tcx ingress は clsact filter より前に走り、XDP は NS を PASS し tcx `l3_forward_v6` が消費するため、flower pref1 は順序上後ろで到達しません——一致条件の問題ではありません（確定度は高いが bpftool 実測は未取得で、第29弾で確定します）。自前 tcx prepend が本命の回避策ですが eBPF 埋め込みと link ライフサイクルが要り、ローカル未証明のため実装していません。上流 datapath の punt が本筋です。第29弾でbpftool実測によりtcx配置を確定し（cradle_tc/cradle_egress link attach、kernel 7.0.0-48-generic）、F69再apply・撤回はPASSも復旧は新規F70（撤回後空フックのInvalid handle不在形。パッチ203でqdisc show読み戻しゲートにより修正、空cradle形状はパッチ204でfwd VRFを描画しない）でFAIL、冷状態NDはF68継続でFAIL、脚4はFAIL・未証明でした。第30弾は全脚実行しました（配備scp承認タイムアウトで一度停止後再開）：脚1 F70 PARTIAL（Invalid handle解消・復旧apply2周全て200も撤回cand-offが新規F71で4回502）、kernel QoS同型面PASS（全apply200）、脚2 A tcx prepend PARTIAL中核成立（順序・冷状態ND・WAN放出なし・unicast退行なし実測。pin adopt・SVI不成立で厳密条件未達、B切替不要）、脚3冷状態ND・同型面PARTIAL（全形状5/5、同型面成立、撤回502 F71、MLD未証明）、直接deb未実施、VM cleanup完了configVersion 1031・br1残留解消。F71は宣言とネスト参照の混同（trim一致検証でネスト参照がトップレベル宣言を満たし、routing_yamlがネスト参照を無条件描画）で、パッチ206で共有述語が両半分を駆動し、宣言組でshow vrf検証をゲートし、merge・readback同型面にも適用しました。F72はzebra再起動で文書・VRF・tcxが揮発し再収束経路が無い件で、パッチ207でzebra watchdogを追加しengine経由full syncで復旧します（単一適用者維持）。第31弾で再起動後running-config空{}を実測確定し、手動applyなし復旧でPASSしました。F73はbridge addr6がadd-switch境界を渡らない件で、パッチ208でsyncgen→add-switch→cradle／VPP SVI描画まで運びます。kernel bridge未描画はparity残件として名指しnoteに残します。Aはパッチ210〜212でコード実装され、第32弾で冷状態ND全形状・WAN放出なし・iperf IPv4約373／IPv6約395 Mbit/s（sender SUM、単一VM veth）を実機証明し、F68冷状態ND解消が確認されました（脚2 PASS。cradleプレーン全体・multilinkの合格ではありません）。第32弾は判定どおり格上げなし：脚1 F74 PARTIAL（SVI echo IPv4／IPv6とも2周5/5でSVI部解消も、bridge transit双方向・iperf全て0/5、LANフレームがWAN経由L3転送でなく別bridgeメンバーへL2 flooding）、脚3同型面PARTIAL（ARP・ff02::1／::2応答、broadcast／DHCP／multicastのWAN放出なし、plain DIA全5/5、kernel QoS HTB・撤回後再apply・全5/5、RSはLAN捕捉まででRA応答未証明）、脚4 MLD未証明（join／query窓でreport捕捉できず、脚5捕捉で遅延MLDv2 report 1件観測も製品欠陥と判定しない）、脚5 VLAN FAIL制限F75（tagged ARP／NSはpunt成立・応答も、taggedローカル宛unicast echoはpuntされずWAN-Aへ転送され0/5）、脚6再起動順序PASS（両順序とも手動applyなし復旧、iperf約456／426 Mbit/s）、脚7撤回残留PASS（VRF・br1・punt／cradle tc・bpffs残留なし）、直接deb未実施、VM cleanup完了configVersion 1106。F74 transitの機構は、bridgeポート入力のL3 transitがcradle L2転送に吸われSVI／FIB経路へ上がらない形まで切り分け済みです。パッチ214でtransit修正をコード実装済みです：reflexion_puntのlocal_macs mapでbridge SVI MAC宛フレームのみpuntし、SVI MACは収束時にplanのsvi_interfacesからruntime収集、routed MACは除外してWAN transitはcradleのL3段に残し、kernel bridge local deliveryとfwd VRF転送がtransitを運びます。VRRP仮想MAC transitは未対応です。制限は名指しのまま残ります：第33弾でパッチ214のdatapath実効はtransit中核について実機証明済みです（双方向5/5、iperf約338／296 Mbit/s、TTL／hlim減衰）が、LAN ARP request 1件・NS 1件がもう一方のbridgeメンバーへfloodしました。漏れコピーはpunt後kernel bridge floodingと判定します（確定に近い。cradle XDPはplain bridge BUMをfloodせずピン留め逆アセンブルで確定、TC l2_switchへはpuntのTCX_PASSがtcx chainを終了させるため到達せず、ホスト発BUM非漏れ1件は未説明）。BUMを全メンバーへfloodするのはVPP bridge domain・cradle L2_MEMBERS・kernel bridge三面共通のswitch意味論であり、「LAN ARP／NS漏れなし」条件はswitch意味論では原理的に満たせません。メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）。datapath変更は行っておらず、F74は閉じました。MLD捕捉・RA応答は未証明のまま（第33弾脚2・3、RA daemon不在）、F75（VLAN taggedローカル宛unicastのWAN転送、保存VLAN deviceType deferred）は制限明記のみで修正未着手、VLAN本実装時判断です。ED-02b.1／b.2・ML-01a・ED-02a.4／b.4閉鎖主張なし、閉じた親はなく未決親21件不変です。
  sysfs 経由で物理 netdev から解決します。kernel
  table 199 の読みは、multilink 帯域テーブルと共有する
  分類器で未存在を空として扱い（F62、パッチ192）、
  zebra-rs の両書き手は native YAML 読み戻し
  （`show running-config yaml`。vtysh 形式は brace
  形式を返す）を検証し、`error reply:` の apply
  結果を名指しで拒否します（F63、パッチ193）。
  backend の metric 検証は `syncgen.rs` にあります
  （保存時・apply 時、`0 <= metric < 2,000,000,000`）。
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

第35弾記録（F76〜F81）：第35弾（2026-12-27、cradle完成脚）は全脚実施しました：A2 IPv6 PASS、B1 multilink中核 PASS、B2 quality PASS、B3 carrier PASS、B5 ECMP PASS。A1 NAT／firewall FAIL（F76）、A4 LAN-NAT FAIL（F76）、A3 tunnel FAIL（F77）、A7 IKEv2 FAIL（F78）、A5 QoS FAIL（F79：HTB上限は実効、DSCPマーキングと逆向きpolicer区別なし）、A6 PARTIAL、B4 IPv6 multilink PARTIAL（priority脚はラボpeerアドレス喪失で未証明）、B6 tunnel egress blocked（前提A3 FAIL）、B7 PARTIAL／BGPはFAIL（F80：zebra-rs文書拒否）、B8 blocked。開示noteは全applyで不在でした（F81）。VM cleanup完了、configVersion 1270。閉鎖主張なし（ED-02a.4／b.4、ED-08、ED-02f.4、ED-04d、AG-09bはいずれも全脚合格ではありません）、未決親21件不変。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。

第36弾記録：第36弾（2026-12-27、F76〜F78橋渡しpuntプローブ。プローブ弾であり、手作業成立は方式証明までで製品合格ではありません）は全脚実施しました：脚0ガード・F81成立（masquerade単独は開示noteが実態一致でapply成功、firewall deny／LAN-NAT／tunnel／IKEv2はいずれもHTTP 502で形状名指し拒否、configVersion不変、部分適用なし、DIA維持）。F76は部分成立で橋渡し中核が成立しました（routed port宛IPv4をcradle_tcより前の手作業tcx puntでkernelへ渡すとmasqueradeとLAN-NATが双方向成立し、fragment／ICMP error、priority／swap steering、bridge回帰も成立、関係捕捉に平文・未変換egressなし）が、firewall denyは製品描画形では不成立でした：fwd VRF配下ではnftables forward hookのINが物理ingress名でなくfwdになるため、iifname描画の是正が必須です（F76副機構、新規番号なし）。load-balancingは分散しませんでした（kernel tableの単一nexthop、egressはWAN-B単独。未成立として開示）。punt併用でDSCPマーキングはワイヤに出ましたが（EF）逆向きpolicer区別は依然なく（F79残件）、HTB上限は実効のままでした。遷移漏れ窓の定量は未実施です（開示）。F77は不成立でした：tunnel decapはXDP段（cradle_xdp）で消費されTC puntに届かず、enslavement／静的neigh／port化／GREの各形とも交通不成立でした。F78は部分成立でした：charonをfwd VRFで起動するとSAが確立し再起動後も再確立しましたが、内側交通は不成立（F77依存）でpeer-origin initiateも未成立でした。fail-closedは保持され平文egressはありませんでした。新規欠陥なし。VM cleanup完了、configVersion 1388、全インタフェース未割当、AF-XDP復帰、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していません。同時進行の本実装（別担当）ではF76 punt拡張A（routed port宛IPv4をreflexion_puntでkernelへpuntし、nftables forward／input／classifyのiifnameをfwd VRF下でも効く形へ是正）を製品コードへ入れますが、ガード解除は本実装＋再検証合格後で、本パッチ群では解除しません。tunnel／IKEv2ガードは維持します。F77／F78はDプローブ（routed portのeBPF無効化）か制限正式化かの次段判断として残し、ここでは決めません。

第37弾記録：第37弾（2026-12-27、F76 punt再検証。ガード一時解除は検証ビルドのみで、製品ビルドのガードは維持）は全脚実施しました：脚0ガードPASS（deny outbound／inbound、port-forward、LAN-NAT、tunnel none、IKEv2 PSKはいずれもHTTP 502で形状名指し拒否、configVersion不変、DIA維持）。脚1 masquerade PASS。脚2 punt直接証明PASS（tcx順序reflexion_punt→cradle_tc、routed_macs、run_cnt増加）。脚3 QoS PASS（HTB上限実効、DSCP EFがワイヤ到達。逆向きpolicer区別が出現しましたが記録のみで、F79の格上げはしません）。脚4 steeringはラボ形状補充後にPASS（priority／swap）、load-balancingは単一egressのみで開示残件です。脚5 bridge PASS。脚6遷移・再起動PASS。脚7遷移漏れ窓は漏れありで合格主張なし（合計1,044件、10クラスタ、各約0.19〜0.24秒、全件未変換、定常時denyは実効、機構未確定）。脚8a deny PASS、8b LAN-NAT 1:1 PASS、8c inbound deny-all PASS、8d port-forward FAIL（新規F82）、8e deny＋LAN-NAT併用PASS。F82は、backend syncgenが`classification.destination.ipProtoPort`の中身を`destination`直下へ平坦化する一方、agentは`destination.ipProtoPort.interface`を読むため、保存形状のport-forward（および同型のnat1to1）が全プレーンで常にapply失敗する欠陥です。パッチ225で修正済み、実機再検証待ちで、合格主張はしません。VM cleanup完了、configVersion 1482、全インタフェース未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除しません（deny／LAN-NAT／tunnel／IKEv2維持）。遷移漏れ窓の機構切り分けとガード解除判断は次段です。
第38弾記録：第38弾（2026-12-28、F82実機再検証、遷移漏れ窓の機構確定、F83）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；cradle（検証ビルド、deny/LAN-NATガードのみ解除）はport-forward PASS、nat1to1 PASSで未変換LAN送信元はワイヤに出ず、edgeAccessはPARTIAL；kernelはport-forward PASS、nat1to1 PASS、edgeAccess PARTIAL；AF-XDPは3形状とも交通成立だがPARTIAL。F82は3プレーンとも実機解消した。edgeAccessは指定外WANで全プレーン素通し（ACLは指定interfaceにのみ付き、他WANにinboundポリシーが無い）で、番号付けせず意味論観測として記録する。inbound deny-allを全WANへ広げるかは本人判断で、ここでは決めない。脚2遷移漏れ窓は機構がnft側と確定し、合格主張なし（1,276件、12クラスタ、各約0.185〜0.242秒、全件未変換。クラスタ中もpunt run_cntは全量継続し、nftサンプラがテーブル不在・不完全を捕捉——rebuild_nftのflush→delete→逐次再投入の窓。定常時deny実効）。パッチ227で修正済み（単一の原子的なnft -f -トランザクション）、実機再定量待ち。新規F83：AF-XDP inbound ACL撤回が毎回502 acl_del retval -142 ACL_IN_USE_INBOUND（plan順撤回が適用中のまま削除し、オブジェクトが未適用で残留）。パッチ228で修正済み（detach先行）、実機再検証待ち。VM cleanup完了、configVersion 1613、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していない（deny/LAN-NAT/tunnel/IKEv2維持）。ガード解除とedgeAccess他WAN意味論は、第39弾再検証後の次段判断である。
第39弾（2026-12-28、漏れ窓再定量、AF-XDP ACL撤回、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；脚1漏れ窓再定量PASS（deny対象UDP 500pps＋masquerade 500pps、再構築12 applyで未変換漏れ0件、masq捕捉39,924件全件変換済み、LAN送信元0、nftサンプラ4,512件でテーブル不在0——パッチ227が実機で漏れ窓を閉じた）；脚2 AF-XDP ACL撤回は撤回PASS（port-forward／nat1to1／edgeAccessとも撤回apply全て200、ACL残留なし、撤回後交通拒否——F83実機解消。edgeAccess他WAN到達607 Mbit/sは同型の意味論観測として記録し判定に混ぜていない）、outbound policy全撤回も200・残留なしだがdeny執行自体が不成立のため脚全体はPARTIAL（新規F85）；脚3回帰PARTIAL（cradle検証ビルドのdeny／LAN-NAT／port-forward／nat1to1とkernel port-forward／nat1to1はPASSで未変換egressなし。bridgeは未割当状態から入る遷移でmember L2 v4・transit v4がブラックホール（新規F84）、multilink steering＋wanNatEnabled併用ではLAN送信元のまま未変換egressし応答が配送されず不成立（新規F86、wanNat offでは成立））；脚4 multilink rules→空遷移プローブはクリーン（apply 200、ml ACL残留なし、ping回復）。F84：cradle bridgeへWAN-B未割当（link DOWN）状態から入るとbridge memberにcradle_tc/cradle_egress/XDPが付着しmember L2 v4・transit v4がブラックホールになった（ARP解決、v6/SVI成立、apply 200）。割当状態から入ると成立し、zebra-rs再起動＋applyで回復——収束が遷移履歴依存。パッチ231で修正済み（bridge memberはebpf無効を明示描画）、実機再検証待ち。F85：VPP系outbound deny ACLが生成されるがLANへ適用されずdeny対象iperfが489 Mbit/sで成立した（fw-default-allowの後続適用がインタフェースのinput ACLリストを置換）。パッチ230で修正済み（インタフェース毎単一チェーンACL、inboundも同型）、実機再検証待ち。F86：AF-XDP multilink steering＋wanNatEnabled併用でsteered egressがLAN送信元のまま未変換で出て応答が配送されず不成立だった（apply 200、開示noteなし。steeredパケットがDPO impositionでNAT44 in2outより前にfeature arcを離れるため）。パッチ232で修正済み（NAT44 output-feature変換＋fwabf arc順序固定）、実機再検証待ち。ガード解除の材料は揃った（漏れ窓0件、F83実機解消、cradle検証ビルドでdeny/LAN-NAT/port-forward/nat1to1の定常執行と撤回が成立し未変換egressなし）が、ガードは解除していない：ガード解除とedgeAccess他WAN意味論は本人判断でここでは決めず、F84をその束に含めるかも同じ判断に含む。tunnel/IKEv2ガードは維持する。VM cleanup完了、configVersion 1775、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。
第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。
第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。
第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第46弾（2027-01-01、KVMラボ、パッチ248〜249到達・触れたファイルのblob一致をorigin/main afa84f4で確認。KVMラボであり従来VM第45弾本体の代替ではなく、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残ります）は脚0〜5を判定どおり格上げなしで実施しました。脚0 LAN-NAT単独（peer返信経路assert入り）PASS、F91解消を実機確認（apply→再apply→撤回→再apply全て200、identity mappingとloopback rx FIB forwarding、ping両方向5/5（mapped宛inbound含む）、iperf outbound約1.67Gbit/s・inbound約2.22Gbit/s、変換egress捕捉、LAN-src漏れ0。wanNat=falseと重ならないmapped prefixでも成立し、撤回後残留なし）。脚1 LAN-NAT＋multilink FAIL（priority/swapともapply 200、変換egressと返信をpeerで捕捉したがping 0/5・iperf双方向不達、返信がdst LAN宛のままWANへ再egressしてループ。切り分けプローブでmultilinkポリシー単独（wanNat=false、LAN-NATなし）でも再現し、F91でもF88でもありません。F88はmultilink＋wanNat形状の別観測として分離）。脚2 nat1to1回帰・重なり形状PARTIAL（nat1to1 wanNat有効でinbound/outbound ping 5/5・iperf成立、撤回挙動も正常でF90 identity抑制は壊れていません。重なり形状ではnat1 inboundは成立する一方、nat1 inbound ACLのdeny-all tailがLAN-NAT返信を落とす併用意味論の残件で、番号付けしません）。脚3 QoS policing区別・EF PASS（EFマーキングtos 0xb8をワイヤで観測、逆方向iperf 9.78Mbit/s（設定10Mbps近傍）でviolateカウンタ増加、順方向約1.60Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、policer_input -2再発なし、撤回後残留なし）。脚4 cradleガードPASS（tunnel VXLAN／IKEv2形状ともF77／F78のfail-closed名指し拒否、configVersion不変、平文・LAN-src egressなし。他5形状も全て名指し502。別観測として番号付けせず記録：cradle DIA applyがdestination空表示のIPv6 static routeで502、未割当IF残留XDPは合格条件外で継続）。脚5 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL・mapped FIB残留なし、AF-XDP復帰、管理経路無事、最終configVersion 72、秘密混入なし）。脚1の機構はF92と番号付けしました（製品欠陥、コードと失敗プローブで機構確定：multilinkのIF inventoryにWAN分類を記録する経路が無く、classify_interfaceの呼び出しが存在せず、lcp create／multilink link行の既定で全WANがLANと分類されたため、lan-rxポリシーがWAN ingressにもattachされ、分類prefixに一致する返信がWANへ再steeringされました。kernel形式の無制限to-prefix ip ruleも同型で、cradleのstatic route形式は同型ではありません）。パッチ250でplanの型付き物理IF記録から分類し、kernel steering ruleをingress IF毎に制限します。実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

### fwagent CLI 対応

原典 Python `fwagent` のコマンドセット（`fwagent.py`、
`fwagent_cli.py`、`cli/` モジュール群、`tools/` から）は
エージェントの運用者向け表面であり、Rust CLI はそれを
踏襲します。以下の対応表が規範です。reflexion 側の意味が
原典と異なる箇所は、意識的な逸脱として明記します。

横断的な違い:

- **デーモン制御。** 原典は常駐デーモンを Pyro4 RPC
  チャネル（`FWAGENT_DAEMON_URI`）で駆動し、`start`、
  `stop`、`reset`/`show` の一部、`cli` / `configure`
  表面全体が RPC 呼び出しです。本エージェントに RPC は
  ありません。CLI コマンドは状態ディレクトリを直接操作
  し、稼働中のデーモンは接続停止フラグ（毎秒ポーリング）
  を観測し、sync のたびに適用済み状態をディスクから
  読み直します。プロセスのライフサイクルは systemd が
  持ちます（`reflexion-agent.service` ↔ 原典の
  `flexiwan-router`）。
- **ローカル設定（`configure` ツリー）。** 原典の
  `configure router …` コマンドは、稼働中ルータへの
  命令的な RPC 書き込みです。ここでは第二の*生産者*で
  あって第二の書き手にはしません。コマンドはローカル
  リクエストストア（状態ディレクトリの
  `local-requests.json`）を編集し、適用済み集合と
  ストアの和集合を sync エンジン（唯一の適用者）で
  converge します。新しいローカル専用 verb
  （`add-local-*` / `remove-local-*`）が通常の変換層を
  通ります。優先順位は、原典と flexiManage の実際の
  関係を写します（保存済み設定はこれらのコマンドを
  知らず、設定の再構築で消えます）。バックエンドの
  設定が権威であり、次の `sync-device` プッシュが
  ローカル slice を上書き・撤回してストアを消去し、
  増分ジョブはそのまま残します。
- **アプリケーション（AG-06）。** 原典のアドオン
  サブシステムは、ルータ設定とは別の API（Python
  エージェント内）によるジョブ駆動ライフサイクルで、
  ここでも同じ形です。5つの verb（`add-app-install` /
  `remove-app-install` / `add-app-config` /
  `remove-app-config` / `exec-app-action`、バックエンドの
  `aggregated` ラッパー、sync 集合が運べるアプリ
  リクエスト）は、状態ディレクトリに永続化した
  レジストリ（`applications.json`）に対して動き、
  適用済み設定集合や EdgePlan には一切入りません。
  2つの種別は、入手可能性の調査で生きたアプリストアが
  無いことを確認したうえで 2026-12-09 に決定しました
  （カタログは運営終了した flexiWAN のクラウドの背後に
  あるバックエンド DB で、存在するのは同梱2つだけで、
  どちらも apt-key と死んだパッケージリポジトリを使う
  Python プラグインのため 26.04 ではそのまま動きません）。
  *ホスト常駐型* — monitorntop のみ: ntop パッケージ
  一式と PF_RING カーネルモジュールはホスト側の
  プロビジョニング（Edge Ansible の opt-in ロール、
  keyring＋deb822 ソース）。エージェントは ntopng
  サービス、その設定ファイル、ローカルリクエスト
  ストア経由の tap/SPAN ミラーを管理し、パッケージが
  無ければ install は明示エラーになります —
  エージェントが実行時にパッケージを導入することは
  決してありません。PF_RING はモジュールがロード
  されていれば使い、無ければ通常キャプチャへの
  フォールバックを注記します。*コンテナ型* —
  remotevpn と一般アドオン: Docker（同じ playbook が
  プロビジョニング）を `docker` CLI 経由で駆動。
  エージェントはアプリの設定ディレクトリを生成し
  （remotevpn ではジョブパラメータからの OpenVPN
  サーバ設定と証明書ファイル、フックスクリプト、
  クライアント経路スナップショット）、コンテナの
  ライフサイクルを管理します。OpenVPN のユーザ認証
  フックは原典 `auth.py` のシェル移植で、トークンの
  `server` claim が指す flexiWAN アカウントサービスへ
  デバイス情報をマージしてログインを POST します
  （原典どおり）。意識的逸脱として記録するもの:
  aggregated ジョブは最初の失敗サブリクエストで止まり
  原典の API 跨ぎロールバックはしません。sync 集合の
  アプリリクエストは設定の収束後に実行します（どちらも
  巻き戻しなし）。クライアント経路は、適用済み集合の
  LAN ネットワークと再配布静的経路の
  configure/start 時点スナップショットで、原典の
  接続ごとの実プロトコル照会とは異なります
  （OSPF/BGP 学習経路は配布されません）。monitorntop の
  uninstall はホストパッケージを残します（playbook の
  共有プロビジョニングであるため。原典は削除しました）。
  remotevpn のコンテナイメージ既定値は
  `kylemanna/openvpn`（install ジョブの `image` と
  `REFLEXION_REMOTEVPN_IMAGE` で上書き可）で、開発環境に
  Docker デーモンが無いため未検証です。アプリ統計は
  原典どおり `get-device-stats` エントリの
  `application_stats` に乗ります。
- **root。** 原典は大半のコマンドで root がなければ
  拒否します。ここに明示的なゲートはありません。状態
  ディレクトリのパーミッションが支配し、playbook の
  インストールでは実質同じことになります。
- **欠けているサブシステム。** この節については残りは
  ありません: 接続回復ウォッチドッグは存在します
  （AG-10。下記「接続回復」参照）。LTE/WiFi の所有は別の
  理由で不在です — 設計によるもの（AG-08、
  2026-12-09 決定）: モデムと WiFi の制御はカーネル
  に委任し、agent はモデムツールを持ちません
  （ModemManager／QMI／AT なし、SIM／APN／バンド
  制御なし、WiFi のモード／SSID 管理なし）。カーネルが
  ネットワークインタフェースとして提示するモデム／
  WiFi デバイスは、`add-interface` で通常のカーネル
  所有インタフェースとして設定します（全データ
  プレーンでホスト `ip` によるアドレスとリンク状態）。
  `add-lte` は方針をもって回答し、LTE/WiFi の読み取り
  verb はバックエンドのモデムなし形状を設計として
  維持します。カーネルへの指示チャネルとして
  NetworkManager を使うことは同じ決定で許容されて
  いますが、現行の emit 範囲は既存のホスト経路で
  足りるため、具体的な bring-up の必要が生じた時点の
  項目として AG-11 に登録しています。

| 原典 | reflexion |
| --- | --- |
| `version` — パッケージ済み版数ファイルからのコンポーネント表 | `version` — 同じ表形式。コンポーネントはホストから実測（`vppctl version`、`vtysh show version`、os-release）するため、表が実態とずれません |
| `daemon [-c fwagent_conf.yaml] [-d debug_conf.yaml]` — デーモン＋Pyro RPC サービス＋接続ウォッチドッグ | `daemon`（`run` の別名）。`-c`/`-d` は読む（AG-07、下記「デーモン設定ファイル」参照）: 等価物のある設定は適用し（`agent.server`、`agent.uuid`、チャンク間隔、`daemon.standalone`、`agent.requests.ignored`、接続ウォッチドッグの2設定）、現状と同一の状態を要求する設定は注記つきで受理し、それ以外は設定名と理由を挙げて起動失敗 — 黙って落とす設定はない。Pyro RPC サービス自体は再現しない（状態ディレクトリ＋停止フラグ＋systemd の構成は不変） |
| `start [-r] [-a]` — RPC: （再）接続、任意でルータ／アプリケーション開始 | `start` — 停止フラグを解除。`-r` は `systemctl start vpp frr` も実行。`-a` は導入済みアプリケーションも開始。デーモンプロセスが落ちていてもフラグは解除され、起動方法を案内します（原典の RPC は黙って失敗しました） |
| `stop [-r/--dont_stop_vpp] [-a] [-q]` — RPC: 切断。既定ではルータとアプリケーションも停止。RPC 失敗時はシェルから VPP を kill | `stop` — 停止フラグを設定（接続中のデーモンは約1秒以内にチャネルを落として待機）。既定では `systemctl stop vpp frr` と導入済みアプリケーションの停止も実行。`-r` でサービス維持、`-a` は受理（アプリケーションは既定で停止） |
| `reset` — プロンプト、デーモン停止、設定 DB＋PPPoE クリア（デーモン側）、アプリケーションリセット、デバイストークン削除、netplan apply、デーモン再開 | `reset` — 同じプロンプト（`-q` で省略）。導入済みアプリケーションを uninstall（best-effort）し、停止フラグを設定し、identity＋適用済み状態を削除（UI の Advanced ページと同じコードパス）。稼働中のデーモンは identity の消失に気づいて終了します。再登録後にサービスを再起動するのは運用者です |
| `reset -s` — ルータ設定のみクリア。VPP 稼働中は拒否 | `reset -s` — 適用済み状態をクリアし、登録は維持。VPP 稼働中の拒否は不要です。sync エンジンは sync のたびに状態ファイルを読み直すため、稼働中に消しても整合します |
| `reset -p` — PPPoE サブシステムのインタフェースもクリア | UI の netplan 編集ストア内の PPPoE エントリ（`ppp*` インタフェース、`pppoe` セクション）もクリアし、UI の netplan ファイルを再適用。PPPoE サブシステムはなく、そのストアだけが PPPoE 形状の状態を持ち得ます |
| `show --agent version` | エージェント＋プロトコル版数の行 |
| `show --agent cache` — デーモンのメモリ内キャッシュ DB のダンプ | 永続状態の要約（登録、ブローカー、適用済み版数／リクエスト数、ルータと停止のフラグ）。メモリ内キャッシュは存在しません。デバイストークンは決して表示しません |
| `show --agent threads` — スタックトレース付き Python スレッド | systemd MainPID の実 `/proc/<pid>/task` 一覧（名前＋TID）。捏造したスタックはありません |
| `show --configuration all/router/system` | 適用済みリクエストセット／バックエンドの最後の適用レコード（`current.json`） |
| `show --configuration multilink-policy` | 適用済みセット内の multilink リクエストと、ターゲットの永続レジストリ状態 |
| `show --configuration signature` | 正規化した適用済みリクエストセットの SHA-256（`cli.rs` に実装。原典のシグネチャと同じくバックエンドとの比較用） |
| `show --configuration router-pending` | 適用中のみ存在する applier のステージングファイル。通常は「保留中の設定なし」 |
| `show --networks all/lan/wan` — ロール付きの設定済みインタフェース | ホストのインタフェース一覧と、適用済み設定が宣言する dev_id 単位の設定済みインタフェースとロール（add-interface パラメータの `type`）。設定がロールを持たなければ不明です |
| `show --database router/system/general/frr/multilink/firewall/qos` — sqlite DB ダンプ群 | ファイルベースの等価物: 適用済みリクエストセット／バックエンドレコード／identity 要約（トークンなし）／適用プラン内の生成済み FRR テキスト／multilink レジストリ／適用済みセットの firewall・qos スライス |
| `show --database jobs` | 存在しない旨を報告: ジョブはバックエンド側にあります |
| `show --database applications` | 導入済みアプリケーションレジストリと、実行状態のライブプローブ（サービス／コンテナ状態） |
| `show --status daemon` — Pyro ping | `systemctl is-active reflexion-agent` とローカル停止フラグ |
| `show --status router` | ルータ稼働フラグ（バックエンドの start/stop-router）と VPP サービス状態 |
| `show --watchdog connection` — 回復ウォッチドッグの状態 | 永続化された回復レコードの状態名（IDLE／IN_PROGRESS／FAILED／RECOVERED）とカウンタ・タイムスタンプ、それにデーモンのローカル状態。原典は稼働中の状態機械に RPC で問い合わせて答えるが、ここではデーモンが遷移のたびにレコードを永続化し、`show` がそれを読み戻す（AG-10。下記「接続回復」参照） |
| `cli [-f script] [-t template] [-I] [-c] [-i api] [-l] [-q]` — 稼働中デーモンへ RPC でエージェント API を実行。`inject_requests` はリクエストファイルを実ルータへ適用 | 実注入（AG-07、下記「実注入」参照）: セットを状態ディレクトリの inbox に置き、稼働中デーモンが backend ジョブと同じ経路で処理する。CLI は結果記録を最大10秒待ち、リクエスト単位の結果を報告（`-I`）。`-i` では原典の `return-value-start … return-value-end` 行を出力（単一リクエストは原典どおりその応答を返し、セットは `{"ok": 1}`）。デーモン不在時に投入したセットは拒否されず次回起動時に処理される — 同期 RPC との文書化された差異。`-t` テンプレートは原典の YAML（構造的置換、ハードウェア節は DMI で選択）と JSON の両方に対応。`-c` は終了時にローカルリクエストストア（適用済み状態）をクリア — 原典がリクエスト DB を消すのと同じ。`-l` は受理（inbox にローカル実体は不要）。オフライン検証は `plan` の役目のまま |
| `dump [-f] [-p] [-c] [--full]` — 約100のシェルプローブを `fwdump-<host>-<ts>.tar.gz` へ。通常＝共通サブセット、full＝コアドンプ含む全て。`-c` はエージェントログを切り詰め。呼び出し側がダンプを3世代保持 | `dump` — 同じ命名とフラグ。通常メンバー: エージェント各ユニットのジャーナル、チェッカー結果、インタフェース一覧、版数（UI のアーカイブ）。`--full` はジャーナルを広げ、適用済み設定ドキュメント（`current.json`、適用済みリクエスト、描画済みプラン）を追加 — identity／トークン／パスワード素材は決して含みません。`-c` は systemd ジャーナルを rotate＋vacuum（ジャーナルにユニット単位のクリアはありません）。AG-07 以降、原典のプローブ全数（111件）を CommandRunner シーム経由で再現: VPP プローブは原典どおり VPP 稼働時のみ実行するが、スキップは記録する。ここに存在しないサブシステムのプローブ（autosense、PPPoE、hostapd、LTE、tap-inject、DPDK HQoS、fwabf の link/attach 一覧）は理由つき unavailable として記録し、`probe-index.txt` に全プローブの処分を一覧する。コピーは1ファイル16MiB 上限（超過は記録）。full の名前は `fwdump-<host>-full-<ts>.tar.gz` で、VPP コアダンプは一覧のみ（本体はコピーしない）。呼び出し側の種別ごと保持3世代は `write_dump` に実装（書き込み後に剪定するためディスク上の件数は3を超えない） |
| `simulate [-c N] [-r] [-d]` — N 台の疑似デバイスを登録し接続保持。`-d` はローカルのデバイス一覧をクリア | `simulate` — 同じ。レジストリは `<state-dir>/simulate/` に永続化。`-d` はローカルレジストリのみクリア。原典もサーバ側のデバイスは決して削除しません |
| `configure agent connection recovery stop` | 実装済み（AG-10）: ウォッチドッグの永続レコードを解除し、ロールバックが有効な間は、それが置き換えたリクエストセットを sync エンジン経由で再適用する — 原典の単独操作「回復が置き換えたものを元に戻す」をこの agent のストアに対する形にしたもの |
| `configure jobs update …` | 非対応: ローカルのジョブ DB がありません |
| `configure pppoe interfaces create/delete …` | 非対応: PPPoE サブシステムがありません（`reset -p` 参照） |
| `configure router interfaces create/delete …`、`configure router span create/delete …` | 実装済み（AG-05）: ローカルリクエストストア＋sync エンジン経由（上記「ローカル設定」参照）— 直接書き込みはしません。インタフェースはストア割当 id 付き tapv2 デバイス（`create tap id <n>` で名前 `tap<n>` が決定的）またはカーネルの `ip tuntap` デバイスとして描かれ、OSPF/BGP の広告は集合のルーティング設定に付きます。意図的な差異（いずれも影響するプランに注記）: fork の VPPSB tun フレーバーと `--no-vppsb` は上流に等価物がありません（tapv2 は常にホスト側を持つ tap）。原典の作成時 feature attach は命令的ですが、ここでは宣言的です。delete は `--dev-id` キーです（原典の `--vpp-if-name` 表記も受理し、ストアに対して解決します）。集合に BGP 設定が無い場合の BGP 広告は、広告せず注記します |
| `--appl_id`（内部用） | 受理して無視 |
| `fwkill`（`tools/common/fwkill.py`）— デーモン＋VPP 停止、startup.conf 復元、任意で設定リセット | `ansible/edge/fwkill.sh`（`/usr/local/sbin/fwkill` へ導入）: `reflexion-agent stop -r -q`、agent/UI/VPP/FRR サービス停止、`startup.conf.baseline` の復元、`netplan apply`。`--clean_cfg` は `reflexion-agent reset -s -p -q` に対応 |

### デーモン設定ファイルと実注入（AG-07）

デーモンの2ファイルは `edge/agent/src/daemonconf.rs` が読む。
エージェント設定（`-c`、原典の `fwagent_conf.yaml`、`FwConfiguration`
が読む）は管理サーバ・デバイス同一性・サブシステムのノブを持ち、
デバッグ設定（`-d`、`debug_conf.yaml`、`load_debug_configuration_from_file`
がデフォルトへ deep-update する）は standalone スイッチ、feature
スイッチ、ignored リクエスト一覧、プロファイラを持つ。どちらの
ファイルの設定も、処分はすべて明示する:

- **適用**（7つ）: `agent.server`（`--server` フラグが優先）、
  `agent.uuid`（machine-id 上書き）、
  `agent.message_transmission.delay_between_chunks`（原典の検証範囲
  10〜5000ms に clamp。チャネルの分割応答の間隔）、
  `daemon.standalone`（管理へ接続しない。注入は処理し、登録も不要）、
  `agent.requests.ignored`（チャネルと注入 inbox が処理せず
  `ok: 1` を返す verb。原典どおり受信点で判定）、
  `agent.watchdog.connection.enabled`／
  `agent.watchdog.connection.router_cfg_window`（接続回復
  ウォッチドッグ。AG-10。下記「接続回復」参照。既定は原典
  どおり on・240秒）。
- **注記つき受理**: このエージェントが既にいる状態を要求する設定 —
  `agent.bypass_certificate: false`（TLS 検証は常時 on）、
  `agent.debug: false`、`edgeui.enabled: true`（UI は別コマンド／
  ユニット）、存在しないサブシステムのスイッチの off 位置、
  空の `network.debugger_interface.ethernets`、`profiling` off。
- **起動失敗（設定名と理由を明示）**: `agent.token`（トークン
  ファイルは読まない。登録は `register` コマンド）、
  `agent.bypass_certificate: true`、`agent.debug: true`
  （ログレベル機構なし）、`agent.daemon_socket`（RPC サービスなし）、
  `agent.logical_interface_ip`（変換層に広告スロットなし）、
  `agent.monitor_wan.*`（品質モニタは適用済み multilink リンク
  専用・1秒固定）、`agent.fqdn_resolver.*`（FQDN リゾルバなし）、
  `agent.watchdog.deadlock.*`（デッドロック監視なし）、
  `agent.vrouter.api_read_timeout`（VPP API の
  I/O タイムアウトは固定定数でスロットなし）、
  `edgeui.enabled: false`（UI はデーモンの管轄外）、STUN／PPPoE／
  autosense の feature スイッチ（両位置とも）と
  `agent.features.wan_monitor`（サブシステムがなくフラグの
  スロットもない）、空でない debugger インタフェース一覧、
  `profiling.enabled: true`。未知キーも任意の深さで名前を挙げて失敗。

実注入（`edge/agent/src/inject.rs`）は、RPC を持たない構成のまま
原典の Pyro 呼び出しに答えるもの: `cli` はリクエストセットを
`<state-dir>/inbox/<id>.json` に書く（stage＋rename で書きかけは
拾わない）。デーモンのウォッチャースレッドが各リクエストを
`client::handle_request`（backend ジョブと同じ入口。したがって
セットの効果は backend プッシュと完全に同じ）で処理し、
`<id>.result.json` にリクエスト単位の応答と原典形状の戻り値を
書く。同期 RPC との差異は構造上3つ残る: inbox は**キュー**である
（デーモン不在時の投入は "Device management not running" で
拒否されず次回起動時に処理される。CLI の待機は報告の打ち切りで
あって取り消しではない）、配送は at-least-once（処理と結果
書き込みの間でデーモンが死ぬと再処理する。全 verb が sync
エンジン経由で冪等なので安全）、変換は**デーモン側**の設定で
行われる（CLI の `--plane`/`--dataplane`/`--ifname` は注入を
調整しなくなり、検証＋注記のみ。オフライン検証は `plan`）。

### 接続回復（AG-10）

接続回復ウォッチドッグは `edge/agent/src/recovery.rs` にある。
原典の形（`fwwatchdog.py`＋`fwrecover_connection.py`）: 接続
ループが接続試行の結果をウォッチドッグへ報告する。永続化された
失敗カウンタが最初の失敗を無視し、2回目から回復の梯子が始まる
— ルータ停止（設定変更が `watchdog.connection.router_cfg_window`
内＝既定240秒のときのみ。0は回復全体の無効化）、既知の良好な
回復 netplan の適用（接続成功のたびに再生成）、autosense の
工場出荷リセット、再起動 — の順で、各段には次の段へ進むまでに
再接続失敗2回の試行が与えられ、状態機械は通して永続化される。

ここでは梯子は、この構成が持つ唯一の回復に畳まれる。sync
エンジンは設定変更が成功するたびに、置き換えた適用済み状態を
スナップショットし（状態ディレクトリの `applied-previous.json`）、
デーモンがウォッチドッグの設定変更時刻を記録するためのフックを
発火する。チャネルは接続試行の結果をウォッチドッグへ供給する
（レコードは供給のたびに `recovery.json` から読み直し、遷移の
たびに永続化するので、武装したエピソードは agent の再起動を
生き延びる）。連続失敗2回目に、最後の設定変更がウィンドウ内で
スナップショットが存在すれば、ウォッチドッグは唯一の段を発火
する — sync エンジン経由でスナップショットへ再収束させる
（`SyncEngine::rollback_to_previous`。スナップショットは回転
せずフックも発火しない）— そしてその後の再接続結果で判定する:
さらに2回失敗すればエピソードは FAILED、成功すれば RECOVERED
に落ち着く（デバイスはロールバックされた設定で動き、backend の
プッシュが取って代わるとレコードは消える）。
`show --watchdog connection` は永続化された状態を報告し、
`configure agent connection recovery stop` はレコードを解除し、
ロールバックが有効な間は置き換えられたリクエストセットを
エンジン経由で再適用する — 原典の単独の回復停止操作を、この
agent のストアに対する形にしたもの。

意識的逸脱（モジュール内にも記録）: netplan／autosense／再起動
の段には等価物がない（agent が所有する netplan ファイルはなく、
autosense はなく、ホスト再起動の権限もない）ため、ロールバック
段が開始できないか試行を使い切ると、状態機械は原典の「梯子を
使い切った」状態である FAILED に落ちる。原典の WAN モニタによる
拒否（インターネットに届く間は回復しない）には相談できる
プローブがここにないため、回復は再接続失敗だけで進む。失敗した
ハンドシェイクはすべて失敗した試行として数える（原典は応答が
全くなかった試行だけを数える）。RECOVERED は新しい失敗列に
対して IDLE と同様に武装する（原典の更新経路には供給すべき
アクティブな段が残っておらず、ディスパッチャがその例外を
飲み込むため、原典でも実質何も起きない）。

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
