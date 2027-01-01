# reflexion ユーザーガイド

このガイドは reflexion システムの運用を扱います。管理側
（バックエンド + フロントエンド）の導入、Edge Ansible による
エッジの導入、エージェントの実行、そしてフロントエンドでの
日常的な管理ワークフローです。ここに書かれたことの裏にある
契約は `architecture.md`、コンポーネント内部は
`internal-design.md` を参照してください。

reflexion システムは2つの半分からなります。

- **管理側**: `reflexion-backend` サービス（Northbound REST
  API + エッジが接続するデバイスチャネル）と、ブラウザまたは
  デスクトップビルドで使う Dioxus フロントエンド。
- **エッジ**: `reflexion-agent` を動かすホスト。管理側に登録し、
  デバイスチャネルを開いたままにし、ホストのルーティング／
  転送設定を管理側が送る内容へ収束させます。

## 1. 管理側の導入

### リリースのダウンロード

タグ付きリリースは、配備形態に合わせた2つの tarball と
`SHA256SUMS` ファイルをプロジェクトの GitHub Releases
ページに公開します。

- `reflexion-management-<version>-x86_64-unknown-linux-gnu.tar.gz`
  — `bin/reflexion-backend` と `frontend/`（静的 Web
  バンドル：`index.html`、JS グルー、wasm モジュール）に
  ライセンスファイルと README を添えたもの。管理ホストが
  動かす2点です。
- `reflexion-edge-<version>-x86_64-unknown-linux-gnu.tar.gz`
  — `bin/reflexion-agent` にライセンスファイルと README を
  添えたもの。エッジホストが reflexion 自体から動かすのは
  agent だけで、データ／制御プレーンは Edge Ansible
  （2節）が入れます。

展開前にダウンロードを検証し、展開後にバイナリを同定します。

```sh
sha256sum -c SHA256SUMS
tar xzf reflexion-management-<version>-x86_64-unknown-linux-gnu.tar.gz
reflexion-management-<version>/bin/reflexion-backend --version
```

バイナリは `x86_64-unknown-linux-gnu` 向けで glibc を動的
リンクします。リリースビルドは Ubuntu 24.04 で行うため
glibc 2.39 以降が必要です（エッジホストの Ubuntu 26.04 は
十分新しい）。各 tarball の README にそのビルドの下限が
書いてあります。リリース成果物には GitHub のビルド来歴
アテステーションも付きます（`gh attestation verify
<tarball> --owner <owner>` で、ビルドしたワークフローに
対して検証できます）。

tarball は本ガイドの残りで述べる経路へそのまま入ります。
変わるのはバイナリの入手元だけで、設定方法は変わりません。
手動なら 1.1 のとおり backend バイナリを動かし、`frontend/`
を 1.2 のとおり自分の静的サーバで配信します。Ansible なら
`reflexion_backend_src` と `reflexion_frontend_dist_src`
（`ansible/management/`）を管理 tarball の中身に、
`reflexion_agent_src`（`ansible/edge/`）をエッジ tarball の
バイナリに向けてください。ソースからのビルドも同等に
サポートされる経路のままで、梱包スクリプト自体は
リポジトリの `scripts/package-release.sh` です。ISO
インストーラや仮想アプライアンスイメージはまだありません
（未決 OP-07）。

### 1.1 バックエンド

バイナリをビルドして実行します（上の管理 tarball を展開して
その `bin/reflexion-backend` を実行しても同じです）。

```sh
cd backend
cargo build --release
./target/release/reflexion-backend
```

起動時にバックエンドは設定を読み、ストアに接続し、必要なら
スキーマを作成して、`httpPort`（既定 **3000**、平文 HTTP）で
待ち受けます。TLS 証明書が設定されていれば、それに加えて
`httpsPort`（既定 **3443**）で同じ API を HTTPS で提供し、
デバイスチャネルは WSS になります。TLS はバックエンド自身が
終端します（rustls）— Node 版と同じ方式で、リバースプロキシは
挟みません。設定は Node 版バックエンドの `configs.js` の
流儀と互換です。

- 任意の JSON オーバーレイファイルが同じキー名
  （`httpPort`、`userTokenSecretKey`、`databaseUrl` など）を
  持ちます。ファイルは環境変数 `REFLEXION_CONFIG` で指定し
  （既定 `./configs.json`、無ければ黙って読み飛ばす）、フラット
  でもプロファイル別の入れ子でも構いません。有効なプロファイル
  は `NODE_ENV`（既定 `development`）で選びます。
- 環境変数がファイルを上書きします。専用名
  （`USER_SECRET_KEY`、`DEVICE_SECRET_KEY`、`HTTP_PORT`、
  `DATABASE_URL`、`MAILER_PROVIDER` など）に加え、任意のキーを
  UPPER_SNAKE_CASE 形で上書きできる一般規則があります。

導入ごとに必ず設定すべきものが2つあります。

- **ストア** — `DATABASE_URL`（キー `databaseUrl`）:
  `postgres://…` の URL は PostgreSQL + JSONB を、
  `sqlite:` の URL（既定 `sqlite://reflexion.db`）は SQLite
  組み込み形態を選びます。SQLite ファイルは無ければ初回
  起動時に作成され、WAL モードで動作するため、単体導入に
  事前のデータベース作成は不要です。systemd 下では絶対
  パスを使ってください（既定は作業ディレクトリ相対）。
  どちらの形態がどのフリート規模に合うかは、条件付きで
  [sqlite-standalone.ja.md](sqlite-standalone.ja.md) に
  実測があります。SQLite 形態のバックアップと復旧は
  5.5 節です。接続中デバイスへの統計ポーリングは
  `statsPollPeriod` ミリ秒ごとです（キー
  `statsPollPeriod`、環境変数 `STATS_POLL_PERIOD`、既定
  30000 で原典の値。1秒未満は1秒にクランプします）。
- **秘密鍵** — `USER_SECRET_KEY` と `DEVICE_SECRET_KEY` が
  ユーザートークンとデバイストークンに署名します。実値を
  設定するか、未設定のままにして初回起動時にバックエンドに
  強い秘密鍵を生成させるか（下記「トークン秘密鍵と
  ローテーション」参照）です。組み込みの既定値は公開の
  開発用プレースホルダで、明示的に設定するとバックエンドは
  起動を拒否します。
- **TLS（任意）** — `HTTPS_CERT` と `HTTPS_CERT_KEY`
  （キー `httpsCert` / `httpsCertKey`）が HTTPS リスナ用の
  PEM 証明書（チェーン）と秘密鍵のファイルを指します。
  Node 版と同じキーです。両方を設定すると `httpsPort` で
  HTTPS が有効になります。証明書は fullchain 形式
  （サーバ証明書が先、後ろに中間証明書）が想定で、fork の
  Let's Encrypt 配置と同じ形です。設定したのに読めない・
  解釈できない・鍵と合わない場合は、**ファイル名を挙げて
  起動エラー**になります — 設定した HTTPS が黙って平文に
  落ちることはありません。両方とも未設定なら平文 HTTP のみ
  で、HTTPS が無効である旨がログに出ます（Node 版はこの
  キーの既定値が自社ベンダの証明書パスで、ファイルが無いと
  何も提供しません）。

初回実行の前に知っておくべき挙動が2つあります。

- **Captcha は fail-closed です。** プロファイルが
  `production` の場合、または `captchaEnforced` が設定されて
  いる場合に captcha が有効とみなされます。有効なのに
  `captchaKey`（`CAPTCHA_KEY`）が空だと、バックエンドは起動
  時に警告を出し、ログイン／登録は全て拒否されます —
  aikonlee fork と同じ挙動です。私設の導入では
  `CAPTCHA_ENFORCED=false` にし（`production` プロファイルも
  使わない）、または Turnstile のキーペアを設定してください。
- **アカウント確認にはメールが必要です。** 登録は設定された
  メーラ経由で確認メールを送ります（`mailerProvider` の既定は
  `smtp`、`mailerHost` / `mailerPort` / `mailerUser` /
  `mailerPassword`、送信元は既定で `noreply@example.com`）。
  到達可能な SMTP サーバを指してください（評価用には mailpit
  のようなローカルの受信サーバで十分です）。
- **TLS 有効時は HTTP から HTTPS へリダイレクトします。**
  `shouldRedirectHttps` の既定は `true`（fork の基本既定値）
  で、その間 HTTP リスナは全リクエストに
  `https://<ホスト>:<redirectHttpsPort>` への `307` で
  応答します（キー `redirectHttpsPort`、既定 **3443**。
  クライアントが HTTPS 到達に使うポートで、ポートフォワード
  の裏では待ち受けポートと異なることがあります）。
  例外は `/.well-known/acme-challenge` 配下だけです。
  `SHOULD_REDIRECT_HTTPS=false` にすると両リスナで API を
  提供します — fork の production プロファイルの挙動です。
  TLS 未設定の間はこのスイッチに効果はありません。

再現可能な導入のために、このリポジトリには Rust 管理側向けの
Ansible プレイブックもあります — `ansible/management/` は
バイナリを専用ユーザの systemd サービスとして導入し、上記の
設定をモード 0600 の EnvironmentFile へ描画し（秘密情報は
ユニットに入らない）、プレースホルダの秘密情報では実行を
拒否し、TLS の組とフロントエンドの dist を配置することも
できます。手作業の経路とプレイブックは、同じバイナリを同じ
方法で設定します。（`reference/` 配下の Ansible ツリーは
*元の Node* バックエンドを導入するもので、互換性の基準として
保持されているのであって、reflexion 自身の導入経路では
ありません。）

#### トークン秘密鍵とローテーション

2つのトークン秘密鍵は、何かが待ち受ける前に起動時に解決
されます。優先順位は、環境変数、JSON オーバーレイの値、
生成秘密鍵ファイル、そして明示的な開発フラグの下でのみ
プレースホルダ、の順です。

- **供給する。** `USER_SECRET_KEY` / `DEVICE_SECRET_KEY`
  （またはオーバーレイキー `userTokenSecretKey` /
  `deviceTokenSecretKey`）に実在のランダム値を設定します。
  これが管理 Ansible の経路で、プレイブックは実値を assert
  してモード 0600 の EnvironmentFile へ描画し、バックエンド
  は秘密鍵ファイルに一切触れません。
- **生成させる。** 秘密鍵を未設定（または空）にすると、
  バックエンドは初回起動時に OS の乱数生成器から32バイトを
  生成し、モード **0600** の秘密鍵ファイルへ永続化します。
  以後の起動では読み戻すため、トークンは再起動を跨いで
  有効です。ファイルは SQLite データベースファイルの隣の
  `reflexion-secrets.json`、PostgreSQL 形態では作業
  ディレクトリ内です。`REFLEXION_SECRETS_FILE`（キー
  `secretsFile`）でパスを上書きできます。ファイルは
  データベースと一緒にバックアップしてください。失うと
  新しい秘密鍵が生成され、旧い秘密鍵で署名されたトークンは
  全て検証できなくなります。group/other が読める秘密鍵
  ファイル（0600 より広いモード）は、黙って締めるのではなく
  起動を拒否します — 秘密鍵が既に漏れた可能性があるため、
  `chmod 600` とローテーションのどちらにするかは運用者の
  判断です。
- **プレースホルダ拒否。** どちらの秘密鍵も、また下記の
  ローテーションスロットも、組み込みプレースホルダ
  `CHANGE_ME_IN_PRODUCTION` に設定すると、変数名を挙げて
  起動エラーになります。唯一の回避はローカル開発専用の
  `ALLOW_DEVELOPMENT_SECRETS=true`（キー
  `allowDevelopmentSecrets`）です。`NODE_ENV` プロファイルは
  既定が `development` のため、この意味を意図的に持たせて
  いません。

**ローテーション。** 各秘密鍵には前任キー用スロット
`USER_SECRET_KEY_PREVIOUS` / `DEVICE_SECRET_KEY_PREVIOUS` が
あります。スロットが設定されている間、前任の秘密鍵で署名
されたトークンは検証でき、新しいトークンは現行の秘密鍵で
署名されます。

1. `*_PREVIOUS` 変数に退任する値を、本変数に新しい
   ランダム値を設定して再起動します。
2. 未失効のトークンを待ち切ります。ユーザーのリフレッシュ
   トークンは既定で7日間（`userRefreshTokenExpiration`）
   生きるため、1週間で全セッションを覆えます。デバイス登録
   トークンは失効しないため、未使用のものが全て使われるまで
   待つか、再発行／削除して期間を縮めます。登録済み
   デバイスはどちらでも影響を受けません — デバイス
   チャネルは保存されたデバイストークンを比較するだけで、
   その署名を再検証しません。
3. `*_PREVIOUS` 変数を外して再起動します。以後は新しい
   秘密鍵だけが検証できます。

Ansible 経路では同じ手順を
`reflexion_user_secret_key_previous` /
`reflexion_device_secret_key_previous` 変数で行います
（`ansible/management/README.md` 参照）。生成経路では、
現在の値を秘密鍵ファイルから `*_PREVIOUS` 環境変数へ
コピーし（コマンドラインではなくモード 0600 の環境
ファイル経由で）、秘密鍵ファイルからその項目を削除して
再起動します — バックエンドが新しい現行秘密鍵を生成し、
旧い方はスロットから検証できます。あとは上記のとおり
待ってスロットを外します。秘密鍵の漏洩が疑われる場合は
待ちを省略してください。スロットを外す（または設定しない）
ことで、その系統の未失効トークンは検証できなくなります —
ユーザーは再ログインし、未使用の登録トークンは再発行が
必要です。

### 1.2 フロントエンド

前提（`frontend/README.md` より）: 安定版 Rust ツールチェイン、
`wasm32-unknown-unknown` ターゲット、Dioxus CLI 0.7 です。

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version 0.7.11
cd frontend
dx serve --platform web        # Web ビルド
```

デスクトップビルドは同じコードに `--features desktop` を
付けたもので、Dioxus デスクトップスタックの通常の WebKit/GTK
システムライブラリが必要です（`frontend/README.md` 参照）。

ログイン画面では **バックエンドのベース URL** を入力します
（既定 `https://localhost:3443`、元のバックエンドの HTTPS
アドレス）。1.1 の Rust バックエンドに対してはそのアドレスを
入力してください — TLS 証明書を設定済みなら
`https://localhost:3443`、既定設定なら
`http://localhost:3000` です。
Web ビルドではセッションはブラウザのローカルストレージに
保持されます。

![管理フロントエンドのログイン画面](images/frontend-login.png)

*ログイン画面。本ガイドのスクリーンショットは、架空の
データ（作り物の組織・デバイス・アドレス）を入れたローカル
デモスタックを 1440×900 のビューポートで撮影したものです。
本番配備ではなく、ビルドされた画面そのものを示します。*

バックエンドはフロントエンドの dist を配信しません —
静的ファイル配信の機能自体がありません。ビルドした dist は
自分で用意した静的サーバで配信し、そのサーバのオリジンを
バックエンドの CORS ホワイトリスト（`CORS_WHITELIST`）へ
追加してください。さもないとブラウザがフロントエンドの
API 呼び出しを拒否します。`ansible/management/` プレイブックは
ビルド済み dist を管理ホストへ配置できます
（`reflexion_frontend_dist_src`）が、配信は静的サーバの
仕事のままです。

### 1.3 初回実行の手順

1. バックエンドを起動します（メールが到達可能なこと、上記
   参照）。
2. フロントエンドを開き、アカウントを登録し、メール確認の
   リンクを完了します。
3. ログインします。**組織**を作成し（作成フォームには
   `group`、単なる名前文字列が必要です）、デフォルト組織に
   します — デバイス／トークンのいくつかのビューはサーバ側で
   デフォルト組織を参照するため、存在しない間は失敗します。
4. 組織の下に**登録トークン**を作成します。トークン値は一覧
   ではマスク表示で、新規作成したものだけ一度だけ全文が
   表示されます — その値がエッジの登録に使うものです。

## 2. エッジの導入

Edge Ansible（`ansible/edge/`）の対象は **Ubuntu 26.04**
で、既定は VM、ベアメタルは明示的な opt-in です（2.3 節）。
起動順に、VPP（VPP データプレーンの場合）、
ルーティング制御プレーン、そして両者の後に順序付けされた
`reflexion-agent` systemd ユニットを導入します。

> **状態:** プレイブックは 2026-12-05 に本人の VirtualBox VM
> （Ubuntu 26.04）で初回の実地実行を行い、全タスクが収束、
> pin した VPP 27.02 daily と FRR 10.5 の導入・起動まで確認
> しました。以下の手順はその実行した手順です。実行で見つ
> かったプレイブックのバグ2件はパッチ15・16で修正済みです。
> VM での実トラフィック検証は未実施です（Phase 6）。

### 2.1 プレーンの選択

`ansible/edge/group_vars/all.yml` の2変数（または `-e` の
上書き）でスタックを選びます。

`edge_control_plane`:

| 値 | ルーティングデーモン | エージェントの設定方法 |
|---|---|---|
| `frr`（既定） | Ubuntu 26.04 アーカイブの FRR 10.5.x（zebra、bgpd、ospfd、staticd。統合された `/etc/frr/frr.conf` 1つ） | vtysh テキスト |
| `zebrars` | zebra-rs 26.12.4、プロジェクト自身の apt リポジトリからピン留め | YANG 形状 YAML（`vtyctl apply`） |

`edge_dataplane`:

| 値 | 転送 | 備考 |
|---|---|---|
| `vpp-dpdk`（既定） | DPDK ポーリングモードドライバの VPP | 物理 NIC で最速、原典互換の土台 |
| `vpp-af-xdp` | AF_XDP 経由で接続する VPP | NIC の所有はカーネルが保持。対象は `edge_af_xdp_interfaces` に列挙 |
| `vpp-dpdk-afpacket-wan` | ハイブリッド（ED-18a）: LAN は DPDK、WAN はカーネル所有 af-packet | WAN 送出がカーネル送信経路を通るため tc HTB がスケジュール可能。WAN netdev は `edge_af_packet_wan_interfaces` に列挙。2.1.1節参照 |
| `kernel` | VPP なし。ルーティングデーモンのカーネル FIB が転送 | エージェントは `ip` アドレス設定、VXLAN / GRE+xfrm トンネル、nftables の NAT／ファイアウォール、tc の QoS をホストコマンドとして描き、multilink ポリシーを自前の `ip rule` とテーブルで経路レベルに操舵する（4.1節） |
| `cradle` | cradle-rs 1.1.10、zebra-rs が起動・監督する eBPF（XDP + TC）エンジン | `edge_control_plane: zebrars` が必要 |

VPP プレーンでは `dpdk_mode` が PCI デバイスの扱いを選び
ます。`no-pci`（既定。tap / af_packet / virtio-user のみ —
制限のある VM でも動く形態）か `vm-nic`（`vpp_pci_devices`
の PCI アドレスを vfio-pci 経由で掴む。`vpp_vfio_noiommu` は
vIOMMU のない VM 向けに既定 true）。ヒュージページは原典
flexiEdge の 1024 × 2MB（`vpp_nr_hugepages`）が既定です。
ハイブリッドプレーンは既定の例外で、`dpdk_mode: vm-nic` が
必須であり、`vpp_pci_devices` は LAN デバイスのみを列挙
します（2.1.1節）。

**ピン留めされた版数**（apt は勝手に動かしません）: VPP は
FD.io `master` packagecloud リポジトリの
`27.02-rc0~975-g84d995637` — 安定版 FD.io リポジトリには
Ubuntu 26.04 向けビルドがないため — で、DPDK は VPP 同梱の
`vpp-plugin-dpdk` を使います。zebra-rs `26.12.4` と
cradle-rs `1.1.10` は zebra-rs の apt リポジトリから。FRR は
Ubuntu 26.04 アーカイブ（10.5.x）です。

#### 2.1.1 ハイブリッドプレーン: `vpp-dpdk-afpacket-wan`（ED-18a）

> **ステータス:** 実装済み（パッチ101–105: プレーン同一性と
> Ansible、名前解決と事前検査、QoS HTB 描画、撤回と
> ウォッチドッグ、本書）。**実機検証はまだです。**実トラフィック
> 下の実行は無く、ライブシェーピング、撤回／永続化、性能は
> Phase 6 ランブック P6-22（登録簿 ED-18a.3–a.5）です。初回
> 配備はベアメタル（2.3節）と同様、検証作業として扱って
> ください。設計記録は
> `docs/edge/phase5/ed18-wan-af-packet-tc-design.ja.md` です。

上流 VPP には送出スケジューラが無いため、`vpp-dpdk` と
`vpp-af-xdp` では QoS ポリシーの outbound スケジューリング行は
数えて開示され、適用されません（分類、DSCP マーキング、
inbound ポリシングは適用されます。4.2節）。ハイブリッド
プレーンは、スケジューリングが要るインタフェース——WAN
ポート——だけ送信経路をカーネルへ戻し、tc HTB のある場所で
スケジュールし、それ以外は全て VPP に残します。

- LAN ポートは DPDK 束縛のままです（`vpp_pci_devices` は LAN
  デバイスのみを列挙）。トンネル、NAT44、ACL ファイアウォール、
  LAN-NAT、multilink 操舵は `vpp-dpdk` と全く同様に VPP に
  残ります。
- 列挙された WAN netdev はカーネル所有のままです（vfio 束縛
  しません）。Ansible が `qdisc-bypass-disable` と物理 MAC で
  VPP af-packet ホストインタフェースを作成するため、VPP から
  の送信はパケットソケット経由でカーネルに入り、
  `dev_queue_xmit` で出ます——物理 netdev のルート qdisc を
  通ります。（AF-XDP ではこれはできません。送信経路がカーネル
  qdisc を迂回するため、`vpp-af-xdp` はスケジューリング縮退を
  共有します。）
- af-packet WAN インタフェースに束縛された QoS ポリシーは、
  物理 netdev に HTB ツリーを描画します——カーネルプレーンが
  描くものと同じツリー（TX レートのルートクラス、limit
  percent で上限する realtime、重みで分け合い空き容量を借りる
  データキュー、best-effort デフォルトクラス）で、VPP が書く
  DSCP マークでキーイングします。そのスケジューリング行は
  適用され、数えて落とされません。af-packet でない
  インタフェースに束縛された行は数えて開示する従来通りです。
  inbound ポリシングは VPP に残り、tc ingress qdisc は描画
  しません。
- アドレス設定は不変です。物理 WAN netdev は IP アドレスを
  持たず、アドレスは VPP インタフェースとその linux-cp tap
  （`vpp<N>`）にあり、FRR／zebra-rs は `vpp-dpdk` と同様に tap
  を見ます。列挙 WAN netdev を netplan や NetworkManager で
  設定しないでください。

**選ぶ条件**（設計 §1）:

- WAN の送出スケジューリングが硬い要件であり、**かつ** WAN
  回線レートが対象ハードウェアでカーネル送信経路が維持できる
  水準を十分下回る時に `vpp-dpdk-afpacket-wan` を選んで
  ください。af-packet はコピー型のカーネルソケット経路です。
  WAN ポートのパケット毎秒上限はカーネルスタック級に落ち
  （小パケット負荷が最初に当たります）、カーネル送信経路と
  HTB は VPP のポーリングコアに加えてパケット毎にホスト CPU
  を消費します。本変種が健全なのは、キャリア回線——通常 NIC
  レートを十分下回ります——が拘束上限である時です。性能数値
  はまだ主張しません。その判断の根拠になるのは対象級
  ハードウェアでの P6-22e 計測であり、VM 数値では決着しません。
- WAN スループットや CPU 余裕がスケジューリングより重要なら
  `vpp-dpdk` か `vpp-af-xdp` に留まってください。ポリシング
  上限は realtime クラスを上から拘束し続けます。
- VPP 機能（multilink プラグイン、LAN-NAT、VPP トンネル形式）
  が全く要らないなら `kernel` に留まってください。ハイブリッド
  構成なしで忠実な HTB が既にあります。`cradle` も tc HTB
  ツリーを描画しますが、固有の限界があります（4.1節）。

**運用者設定。** `ansible/edge/group_vars/all.yml`（または
`-e` 上書き）で:

```yaml
edge_dataplane: vpp-dpdk-afpacket-wan
dpdk_mode: vm-nic                     # 必須。no-pci は拒否
vpp_pci_devices: ["0000:03:00.0"]     # LAN デバイスのみ
edge_mgmt_interface: eno1             # WAN 候補には決してならない
edge_af_packet_wan_interfaces: [eno2] # 全 WAN netdev、カーネル名
edge_af_packet_wan_mtu: 1500          # ホップ両側で単一 MTU
edge_af_packet_wan_offloads: "on"     # 下記 D4 注記参照
```

`edge_af_packet_wan_mtu` はホスト netdev と VPP ホスト
インタフェースの両方を単一変数でサイズし、ジャンボフレームの
ブラックホールへ乖離できないようにします。上げる場合（例えば
9000）は WAN 経路全体がその MTU を運ぶ時だけにしてください。
インタフェースリストは agent unit にも渡され
（`REFLEXION_AF_PACKET_WAN_INTERFACES`）、agent は適用毎に適用
設定と照合します。カーネル所有の LTE／WiFi インタフェースは
既存の扱いのままで、af-packet 候補ではありません。カーネル
WAN 処理用に VPP ワーカ集合（`vpp_main_core`、`vpp_workers`）
の外に少なくとも1コアを残し、WAN netdev の IRQ をそこへ固定
してください。選択は配備に記録してください。

**オフロード: D4 の帰結を率直に。**既定
`edge_af_packet_wan_offloads: "on"` は WAN netdev で
tso/gso/gro を有効のままにします。これは本人の意図的決定
（2026-12-13、性能優先、設計判断 D4）であり、ドライバ既定
ではありません——Ansible が列挙 netdev 全てに ethtool で明示
設定します。代償は会計精度です。HTB に入る GSO スーパーパケット
は大きな1パケットとして会計されるため、クラスレートと
バースト挙動はワイヤサイズパケット比で歪み、realtime limit
percent とデータキューの分け前は GSO 負荷下では厳密でなく
近似になります。`"off"` にするとオフロードを明示無効化し、
高い CPU コストで正直な HTB 会計になります。どちらでも選択は
配備に記録され、P6-22e 計測で既定を見直すことがあります。

**拒否規則。**プレイブック（何かを導入する前）と agent
（適用時、部分適用前）は、違反者を名指しして拒否します。

- 管理インタフェースが `edge_af_packet_wan_interfaces` に
  ある場合。
- 同一デバイスが `vpp_pci_devices` にあり、その netdev が WAN
  リストにある場合（デバイスは vfio 束縛とカーネル所有を
  両立できません）。
- WAN リストが空のハイブリッドプレーン（それは手順の増えた
  `vpp-dpdk` です）、または `dpdk_mode: no-pci` の場合。
- 適用設定内の type-WAN インタフェースが列挙されていない
  場合——スケジュール済み／未スケジュール WAN の混在は拒否
  され、全 WAN インタフェースが af-packet でなければ
  なりません。
- 列挙 netdev が不在、admin-down、またはグローバル IP
  アドレスを持つ場合（キャリア不在だけでは拒否しません。
  未接続回線はリンクダウンとして現れ、無関係な設定変更を
  止めません）。
- af-packet インタフェースが VPP に無い場合、または qdisc
  バイパスが有効／未証明の場合（バイパス有効は qdisc を黙って
  迂回します——本プレーンが決して隠してはならない唯一の
  失敗です）。

**失敗挙動。**本プレーンの目的はスケジューリングであるため、
黙ってスケジュールしないことが唯一許容できない結果であり、
本プレーンに注記で数える「スケジューリング以外適用済み QoS」
という結果はありません——その正直な結果は `vpp-dpdk` が既に
提供します。`tc` が使えない、または HTB ツリーの描画／適用に
失敗した場合、適用は部分適用前に硬く失敗し、前プランが
復元されます。途中で失敗した再構築はまず前ツリーを復元する
ため、WAN が半分構築されたツリーのままになることは
ありません。VPP が af-packet インタフェース無しに（または
バイパス有効／未証明で）戻った場合、ウォッチドッグは名指し
`af-packet-unverified` エラー状態に入ります——不在
インタフェースと対処をログし、部分復元を試みず——その復帰時に
復元し、何かを設定する前にバイパス無効を再検証します。QoS
ポリシー除去はツリーを除去します。データプレーンを離れる
切替はツリーと af-packet インタフェースを除去します（切替
実行では netdev が分かるよう `edge_af_packet_wan_interfaces`
を埋めたままにしてください。WAN デバイスの DPDK への返却は
その後 `vpp_pci_devices` に入れた明示再実行です）。管理
インタフェースはこれら全経路で決して qdisc 対象になりません。

### 2.2 プレイブックの実行

```sh
cargo build --release            # edge/agent/ で、エージェントのバイナリを作る
cd ansible/edge
ansible-playbook -i inventory setup.yml
ansible-playbook -i inventory setup.yml -e dpdk_mode=vm-nic \
    -e '{"vpp_pci_devices": ["0000:00:05.0"]}'
ansible-playbook -i inventory teardown.yml
```

プレイブックはエージェントのバイナリを導入し（変数
`reflexion_agent_src`、既定は `edge/agent/` のリリースビルド。
バイナリが対象に既にある場合は `""` にする）、
`reflexion-agent` ユニットを有効化します。ユニットが保証
するのは起動順序（VPP → ルーティングデーモン →
エージェント）だけです。エージェントが何かできるようになる
には、まずデバイス登録が必要です（次節）。登録は運用者の
手順で、プレイブックには含まれません。

稼働中のホストで制御プレーンを切り替えるのは、プレイブック
の再実行 + 再 sync です。エージェントは適用済み状態の中で
プレーン変更に気付き、full apply で収束します。

### 2.3 ベアメタル

> **状態:** ベアメタルは設計上サポートしますが、検証はまだ
> です。ベアメタルでの実行は一度も無く、初回は Phase 6 の
> 一部として ED-02 の検証の大半（実 NIC での DPDK PMD、
> IOMMU グルーピング、hugepages 確保、リンクネゴシエー
> ション、実トラフィック転送）を共有します。最初の1台は
> 本番導入ではなく、コンソールアクセスのある検証作業と
> して扱ってください。

`edge_target: baremetal` を設定します（既定の `vm` は従来
通りです）。するとプレイブックは、何かを導入する前に
`ansible/edge/tasks/target-checks.yml` のチェックを実行し
ます。中心は管理アクセスの保護です。指定した管理インタ
フェースが存在し、グローバル IPv4 アドレスを持ち、WAN/LAN
リストにも AF_XDP リストにも DPDK の PCI リスト（`/sys`
経由で現在のカーネルインタフェースに解決して照合）にも
現れないことを要求し、VPP/DPDK が管理用インタフェースを
掴む構成は拒否します。あわせて、vfio の noiommu モードは
`edge_baremetal_allow_unsafe_noiommu: true` で IOMMU 無し
ハードウェアの無制限 DMA を受け入れない限り拒否し、CPU/
メモリのサイジング、LAN 未指定、hugepages 確保状態、
IOMMU グループ不可視については警告します。

**ハードウェア。** 要件は2系統あり、同じ文書ではありま
せん。原典 flexiWAN のシステム要件（エージェントの
System Checker が強制する閾値）は、CPU 2コア以上（QoS
使用時は3コア）、RAM 4 GiB 以上（8 GiB 推奨）、ディスク
16 GiB、NIC 2枚以上です。reflexion の pin はその上に
独自の前提を重ねます。VPP プレーンは VPP 起動前に
`vpp_nr_hugepages` × 2 MiB（既定 1024 × 2 MiB = 2 GiB）を
確保し、VPP のポーリングワーカーはコアを占有するので
（メインコア + ワーカーに管理プレーンの余裕を見てくだ
さい。2 vCPU の VM は管理経路が飢餓し 4 vCPU 化で安定
しました）、DPDK バインドには同梱 DPDK に PMD のある
NIC と、ファームウェアで有効化した IOMMU（VT-d / AMD-Vi）
が必要です。USB NIC には DPDK 経路が無いため、データ
プレーンには PCIe NIC を使ってください。Secure Boot 下
では、opt-in の `edge_ntop` の PF_RING DKMS モジュールに
MOK 署名が別途必要で、カーネル更新で未ビルドのままに
なることがあります。

**NIC 計画。** 物理ポート3つが無理のない形です。管理
（常時カーネル所有、静的アドレス、SSH）、WAN、LAN です。
2ポート（管理 + WAN、LAN は別途または片腕）でも動き、
LAN 未指定時はプレイブックが警告するので選択は意識的に
なります。導入前に全ポートの役割を決め、データプレーン
各ポートの PCI アドレスを記録してください（`lspci -D`、
`ethtool -i`）。`vpp_pci_devices` は PCI アドレスで、
インタフェース指定はカーネル名で書き、チェックが両者を
相互照合します。

**インストーラの流れ。** 公式イメージから Ubuntu Server
26.04 を導入します。インストーラでは管理インタフェース
だけを設定し（静的アドレス推奨）、OpenSSH サーバを有効化
してください。WAN/LAN は netplan で未設定のままにします。
アドレス付けはエージェントの担当で、後で DPDK がバインド
するポートに netplan のアドレスがあると混乱の元です。
ヘッドレス機では、ハードウェアにシリアルコンソール
（IPMI SOL または物理 UART）があれば初回起動前に設定
します。`/etc/default/grub` の `GRUB_CMDLINE_LINUX` に
`console=tty0 console=ttyS0,115200n8` を追加し、
`update-grub` を実行、`serial-getty@ttyS0` を有効化して
ください。管理アドレスへの SSH 到達を確認してから、手元
からプレイブックを実行します。

```sh
ansible-playbook -i inventory setup.yml \
    -e edge_target=baremetal \
    -e edge_mgmt_interface=eno1 \
    -e '{"edge_wan_interfaces": ["eno2"],
         "edge_lan_interfaces": ["eno3"],
         "vpp_pci_devices": ["0000:03:00.0", "0000:04:00.0"]}' \
    -e dpdk_mode=vm-nic -e vpp_vfio_noiommu=false
```

（`dpdk_mode=vm-nic` は「列挙した PCI NIC を vfio-pci に
バインドする」の歴史的な名前で、ベアメタルでも同じ機構
です。`edge_dataplane: vpp-af-xdp` やカーネル系プレーン
では PCI バインドは起きず `vpp_pci_devices` は空のまま
です。AF_XDP のインタフェースリストも同じようにチェック
されます。）

**初回起動の確認。** 実行後、そして hugepages・vfio
バインド・ユニット順序が本当に効く再起動後にもう一度、
次を確認してください。管理 SSH が応答すること、
`systemctl status vpp frr reflexion-agent`（または
`zebra-rs`）、`grep HugePages /proc/meminfo` で確保が
見えること、`lspci -k` でデータプレーン NIC が
`vfio-pci`、管理 NIC がカーネルドライバであること、
エージェントのローカル UI の System Checker が緑である
こと。その後にデバイス登録（3節）を行います。

**復旧。** それでも管理アクセスを失ったら、シリアル
コンソールかローカルキーボードを使います。
`systemctl stop vpp reflexion-agent` でデータプレーンを
止め、`fwkill` で素の netplan に戻し、同じ
`vpp_pci_devices` リストを渡した `teardown.yml` が NIC を
vfio-pci からカーネルドライバへ戻します
（`driver_override` の消去と再プローブ）。誤って管理役を
取られた NIC は手作業でも同じ手順で取り戻せます。
`echo "" > /sys/bus/pci/devices/<pci>/driver_override`、
unbind、`echo <pci> > /sys/bus/pci/drivers_probe` です。

## 3. エージェントの実行

```
reflexion-agent register --server https://manage:3443 --token <組織の登録トークン>
reflexion-agent run        # バックオフ付きで再接続（別名: daemon）
reflexion-agent status     # 登録状態 + 適用済み設定の版数
reflexion-agent rollback   # 前の設定を復元
reflexion-agent plan FILE  # オフライン: リクエストセットが含意するエッジプランを表示
reflexion-agent ui         # ローカル Web UI（3.1 参照）
reflexion-agent version    # コンポーネント版数（エージェント、プロトコル、VPP/FRR）
```

運用者向けコマンドは原典 `fwagent` のセットを踏襲します
（意味の対応と、本エージェントが異なる箇所は内部設計書の
「fwagent CLI 対応」を参照）:

```
reflexion-agent stop           # バックエンドから切断（ルータも停止;
                               # -r はルータを維持、-a は互換のため受理）
reflexion-agent start          # 再接続（-r はルータサービスも開始）
reflexion-agent reset -s       # 適用済み設定をクリアし、登録は維持
reflexion-agent reset          # フルリセット: 登録 + 設定
                               # （-p は PPPoE エントリも消去、-q はプロンプト省略）
reflexion-agent show --status daemon        # デーモンは動いているか
reflexion-agent show --configuration all    # 適用済み設定
reflexion-agent show --networks all         # インタフェースとそのロール
reflexion-agent dump           # サポートアーカイブ（fwdump-<host>-<時刻>.tar.gz;
                               # --full は適用済み設定とプローブ全数を追加;
                               # 種別ごとに最新3件を保持）
reflexion-agent cli -f requests.json   # リクエストセットを稼働中デーモンへ注入
                               # （backend プッシュと同じ適用。-I で単位結果、
                               # -t は JSON／YAML テンプレート）
reflexion-agent simulate -c 10 --token <トークン>   # 負荷試験: 疑似デバイス10台を保持
```

`stop`/`start` はデーモンを kill しません。接続状態を状態
ディレクトリに記録し、稼働中のデーモンは約1秒以内にそれに
従います（プロセス自体は systemd のもの:
`systemctl stop reflexion-agent` がデーモンを止めます）。
`reset` は確認を求めます — 先に管理フロントエンドで
デバイスを削除してください — `-q` で省略できます。実行後は
再登録し、エージェントサービスを再起動してください。長い
オプション名は原典のアンダースコア表記も受理します
（`--dont_stop_vpp` は `--dont-stop-vpp` と同じ）。短い
オプションは原典の文字を踏襲します。

`run`/`daemon` は原典の2つの設定ファイル
`-c fwagent_conf.yaml` と `-d debug_conf.yaml` も読みます。
等価物のある設定は適用され（管理サーバ、machine-id の
上書き、チャンク間隔、デバッグ側の standalone モードと
ignored リクエスト一覧）、このエージェントにないものを
要求する設定は、設定名と理由を示して起動を止めます —
黙って無視される設定はありません。`cli` の注入は状態
ディレクトリ経由のキューです。デーモンが動いていなければ
リクエストセットは拒否されず、次回デーモン起動時に処理
され、コマンドは「キュー済み」と報告します。

全サブコマンド共通のオプションは `--state-dir DIR`（既定:
環境変数 `REFLEXION_AGENT_STATE` が設定されていればその値、
なければ `/var/lib/reflexion-agent`）と `--machine-name NAME`
（既定: ホスト名）。`register` は `--server`（既定
`https://localhost:3443`）を取り、`--token` が必須です。
`run` と `plan` は次を取ります。

- `--plane frr|zebrars`（既定 `frr`）— ホストに導入された
  制御プレーンと一致させる必要があります。
- `--dataplane kernel|cradle|vpp-af-xdp|vpp-dpdk|vpp-dpdk-afpacket-wan`
  （既定 `vpp-dpdk`）。`cradle` は `--plane zebrars` が
  必要で、ハイブリッド値は2.1.1節です。
- `run` は登録時に返ったチャネル接続先を上書きする
  `--broker HOST:PORT` も受けます。

`plan` はさらに、変換に必要な dev_id → VPP インタフェース名
の解決を与える `--ifname DEV=VPPNAME`（繰り返し可）を受け
ます。FILE から `sync-device` のリクエストセット（
`{"requests": [...]}` オブジェクトか素の配列）を読み、結果の
エッジプランを、システムに触れずに表示します — 設定が何を
するかを点検する方法です。

登録の流れ:

1. `register` が組織トークンとともにマシンの identity と
   インタフェース一覧をバックエンドへ送ります。バックエンドが
   受け付けない `devId`（有効なのは PCI / USB / VLAN 形式）の
   インタフェースはサーバ側で除かれ、1つも残らなければ登録
   は失敗します。インタフェース一覧はホストのカーネルから
   見える棚卸し（`/sys/class/net` と `ip addr`）で、各
   エントリは sysfs パスから導出した `devId` を持ちます。
2. 発行されたデバイス identity は状態ディレクトリに永続化
   されます（`identity.json`、モード 0600 と `machine-id`
   ファイル）。
3. フロントエンドで**デバイスを承認**します。バックエンドは
   登録済み *かつ承認済み* のデバイスだけをチャネルに受け
   入れます。
4. `run` は WebSocket チャネルを開いたままにし（指数バック
   オフ、1秒から倍増して60秒まで、で再接続）、バックエンドが
   送る設定を適用し、統計ポーリングに答えます。

### 3.1 ローカル Web UI

`reflexion-agent ui` はローカル設定用 UI — 原典 flexiEdge の
:8080 Web UI の相当物 — をエージェントバイナリ自身のモード
として提供します。デバイス登録前でも動くことが要点です
（エッジのプレイブックは `reflexion-agent-ui` ユニットとして
導入し、既定で有効。`edge_agent_ui: false` で無効化できます）。
見た目は原典に倣い、濃紺のサイドバー、白いトップバー、淡い
背景の上の白いカード、ピル型の状態バッジで統一しています。
ページは6つです。

- **Home**（`/`）— デバイス情報を原典のラベル／値の2列で
  表示します。ホスト名、OS とカーネル、エージェントと
  プロトコルの版数、デバイス ID、登録状態とブローカー、
  適用済み設定の版数、そしてデバイス管理／データプレーン
  （VPP）／ルーティング（FRR）各サービスの状態を
  running／stopped のピルで示します。
- **System Checker**（`/checker`）— ホストを flexiWAN の
  システム要件（OS、CPU コア数、メモリ、ディスク、hugepages、
  vpp／ルーティングデーモン／エージェント各サービスの状態、
  NIC 数、バックエンド到達性）と照合し、各行に Passed／
  Warning／Failed のピルを表示します。失敗がある場合は
  警告帯も出ます。安全に直せる行には **Fix** ボタンが出ます
  （`vm.nr_hugepages` を実行時に 1024 へ引き上げる
  — VPP サービス実行中は出ません — 、または停止中の
  vpp／ルーティング／エージェント各サービスの起動）で、
  確認ページを挟みます。修復後はその行を再チェックして
  新しい結果を報告します。それ以外の行は、何を変えるべきか
  が書かれるだけで、ここからは直せません。チェッカーが
  パッケージを入れたり、ネットワーク設定を変えたり、
  インタフェースをバインドしたりすることはありません。
  修復には UI が root で動いている必要があります。
- **Interfaces**（`/interfaces`）— ホストの実インタフェース
  一覧（MAC、MTU、リンク／キャリア、ドライバ、アドレス）。
  UI が root で動いている場合、インタフェースごとに静的
  IPv4 アドレス、ゲートウェイ、DNS サーバも設定できます。
  保存すると UI 管理の netplan ファイル
  （`/etc/netplan/60-reflexion-ui.yaml`、旧版はタイムスタンプ
  付きバックアップとして保持）を書き、`netplan generate`
  で検証してから適用します。データプレーン（VPP/DPDK）が
  所有するインタフェースはカーネルのインタフェースでは
  ないため表示されません。
- **Settings**（`/settings`）— 登録状態（バックエンド URL、
  ブローカー、適用済み設定の版数、エージェントサービスの
  状態）と登録フォーム。組織トークンを入力すると CLI の
  `register` とまったく同じリクエストを実行します。登録後は
  上記ステップ3と同様にフロントエンドでデバイスを承認して
  ください。
- **Troubleshoot**（`/troubleshoot`）— `reflexion-agent` と
  `reflexion-agent-ui` 両ユニットのジャーナル（行数と部分
  文字列フィルタ付き）に加え、**Download all logs** で
  ジャーナルのエクスポート、システムチェッカー結果、
  インタフェース一覧、版数情報をまとめた `.tar.gz` を
  取得できます（原典の fwdump 相当）。アーカイブはこれらの
  テキストだけから組み立て、デバイスの identity、UI
  パスワード、登録トークンは決して含めません。
- **Advanced**（`/advanced`）— System Services 表（デバイス
  管理、UI 自身、VPP、FRR）で状態ピルとサービスごとの
  再起動ボタンを備え、危険ゾーンとして **Clear Device
  Configuration**（適用済み設定を削除。登録は残ります）と
  **Reset Device**（identity と適用済み設定を削除し未登録
  状態に戻します。原典と同様、先に管理フロントエンドで
  デバイスを削除してください）を備えます。どちらの操作も
  実行前に別の確認ページを挟みます。

![agent ローカル UI の Home ページ](images/agent-home.png)

*Home: デバイス情報、登録状態、サービスのピル（デモ撮影。
このホストでは systemd ユニットが未導入のため、ピルは
その通りに表示しています）。*

![agent ローカル UI の System Checker](images/agent-system-checker.png)

*System Checker: Passed／Warning／Failed の行と、安全な
修正がある行の Fix ボタン。*

![agent ローカル UI の Troubleshoot ページ](images/agent-troubleshoot.png)

*Troubleshoot: 行数とフィルタ付きのユニットジャーナルと、
全ログのダウンロード。*

![agent ローカル UI の Advanced ページ](images/agent-advanced.png)

*Advanced: System Services 表と危険ゾーン（設定クリア／
デバイスリセット）。*

アクセス制御: 管理パスワードは環境変数
`REFLEXION_UI_PASSWORD` か状態ディレクトリの `ui-password`
ファイルで設定します。設定時は `/login` にログインフォーム
が出て（ユーザ `admin`）、ログイン成功でセッションクッキー
（HttpOnly、有効期間12時間、トップバーに Logout）を発行し、
未認証のリクエストはログインページへリダイレクトします。
**パスワード未設定の場合、UI はループバックインタフェース
にだけ bind し、ログインも省きます** — LAN アドレスで無認証
に晒すことは決してしません。

![agent ローカル UI のログインページ](images/agent-login.png)

*ローカル UI のログイン（ユーザ `admin`、設定した管理
パスワード）。*

`--bind`／`--port`（既定 8080）
で待ち受け先を変更できますが、パスワードなしの非ループ
バック `--bind` はループバックへ戻されます。UI は既定で
平文 HTTP です。LAN では（原典の管理ネットワークのような）
信頼できるセグメントでの設定ツールとして扱い、インター
ネット向けのサービスにしないでください。

HTTPS（任意）: 証明書ペアを設定すると — `ui` コマンドの
`--https-cert CERT --https-cert-key KEY` オプション、または
環境変数 `REFLEXION_UI_HTTPS_CERT`／
`REFLEXION_UI_HTTPS_CERT_KEY`（Edge プレイブックの
`edge_agent_ui_https_cert`／`edge_agent_ui_https_cert_key`
変数は後者を供給します） — 同じポートが HTTPS になり、
セッションクッキーに `Secure` が付きます。挙動は Backend
の TLS 方式と同じで、両ファイルが設定され読み込めれば
HTTPS のみ（ブラウザは `https://…` を開く）、片方のみ・
読み込み不能・ペア不一致ならファイル名を挙げて起動を
拒否し、両方未設定なら平文 HTTP で、起動ログに HTTPS が
未設定である旨が出ます。HTTP→HTTPS リダイレクトは
ありません — UI はポートが1つだけで、Backend のような
リスナ2つ構成ではないため、ペアを設定すると `http://` の
ブックマークは使えなくなります。

## 4. 管理ワークフロー

フロントエンドのサイドバーは原典 flexiWAN の UI に倣って
います（Home、Dashboards、Account、Users、Inventory、
Traffic Optimization、Security、High-Availability、
App Store、Troubleshoot）。コードが実装している画面は
次の通りです。

- **ダッシュボード** — ネットワーク接続性（各デバイスの
  承認／接続状態、報告がある場合のリンクモニタの
  インターネットアクセス、デバイス間のトンネル）、世界地図
  （保存された座標を経緯線付きの座標プロットに描画。地図
  タイルは読み込まず、座標の無いデバイスはプロットの下に
  一覧表示）、トラフィック PPS/BPS（保存されたデバイス毎
  統計から全デバイスの受信／送信レートを集計。バイト
  レートは B/s と表示）。

- **アカウントと組織** — アカウント選択。組織の一覧、作成、
  デフォルト組織の選択、削除。メンバー（一覧、招待、除去）。
  組織ごとの通知設定と通知一覧。
- **登録トークン** — 一覧（マスク表示）、作成、削除。
- **デバイス** — 一覧と詳細: 承認、設定適用、削除、静的経路
  （一覧／追加／削除）、設定・状態・ヘルス・統計・トンネル・
  ログの JSON ビュー。
- **トンネル** — デフォルト組織のアクティブなトンネルと、
  最小の作成フォーム（デバイス→peer、または2デバイスの
  サイト間。暗号方式とルーティングを選択可）。作成は原典の
  `POST /api/devices/apply` の `tunnels` メソッドを使い、
  パスレーベル選択と hub-and-spoke は API のみ。
- **パスラベル** — 一覧、作成、削除。ラベルはパス選択の構成
  要素です。トンネルまたは DIA（ダイレクトインターネット
  アクセス）インタフェースがラベルを持ち、ポリシーはラベル
  で経路を決めます。
- **パス選択（multilink）ポリシー、QoS ポリシー、ファイア
  ウォールポリシー、IPsec ピア、アプリケーション識別、VRRP
  グループ、デバイスジョブ、アプリストア、請求書**は、名前
  付きコレクション＋フィールド単位エディタで提示されます
  （API が許す範囲で作成／編集／削除。ジョブ、アプリストアの
  カタログ — 購入も可 —、請求書は読み取り専用詳細）。
  モデル化するフィールドはゴールデンマスター由来で、正の
  形状は引き続きゴールデンマスターです。エディタがモデル化
  しないフィールドは保存時にそのまま保持され、自由形式の
  部分木（QoS ポリシーの outbound／inbound など）は
  フォーム内の JSON として編集し、raw JSON のドキュメント
  表示も残ります。

以下の画面はデモデータの撮影です（1.2 の注記参照）。
架空の組織に7つの拠点エッジがある状態です。

![組織サマリー](images/frontend-summary.png)

*Summary: 組織のデバイスとトンネルのカウンタ。*

![デバイス一覧](images/frontend-devices.png)

*Devices: デバイス毎の承認と接続状態。*

![ネットワーク接続性ダッシュボード](images/frontend-connectivity.png)

*ネットワーク接続性: リンクモニタのインターネットアクセス
付きのデバイスと、その間のトンネル。*

![世界地図ダッシュボード](images/frontend-world-map.png)

*世界地図: 保存された座標を等距円筒の座標プロットに描画。
座標の無いデバイスは下に一覧表示されます。*

![トラフィック PPS/BPS ダッシュボード](images/frontend-traffic.png)

*トラフィック PPS/BPS: 保存された統計から集計した全
デバイスの受信／送信レート。*

![パス選択ポリシーのエディタ](images/frontend-policy-editor.png)

*パス選択ポリシーのフィールド単位エディタとそのルール。
raw JSON 表示は1クリックで切り替えられます。*

### 4.1 パス選択と品質ベースルーティング

パス選択ポリシーはルールの列です。各ルールはトラフィックを
分類し（アプリケーション、アプリケーションのカテゴリ／
サービスクラス／重要度、または IP/ポートで）、パスラベルを
グループに割り当て、グループごとに選択順序を持ちます。

- **priority** — フェイルオーバー: ラベルを順に試す。
- **load-balancing** — トラフィックをグループのラベル間に
  分散する。
- **link-quality** — 計測したリンク品質（トンネルの損失、
  遅延、ジッタ）でラベルを選ぶ。

ルールはさらに fallback（宛先で経路を決める、または破棄）と、
既定で有効なデフォルト経路の上書きを持ちます。

link-quality については **UI で調整するものは何もありま
せん** — flexiWAN のドキュメントにある QBR の挙動と一致
します。ただしエッジが品質グループで実際に何をするかは
仕様化されています。各ルールは *サービスクラスのプロファイル*
（トラフィックのアプリケーション識別から）に解決され、
リンクは計測した損失 / RTT / ジッタがプロファイルの上限
以下にある間だけ適格です。出荷時の既定値は ITU-T G.1010
から導出されています。運用者にとって下表が「この種の
トラフィックにはどこまでが十分か」の初期値の意味です。

| サービスクラス | RTT 上限 | 損失上限 | ジッタ上限 |
|---|---|---|---|
| telephony | 300 ms | 3 % | 10 ms |
| multimedia-conferencing | 300 ms | 1 % | 10 ms |
| real-time | 400 ms | 1 % | 20 ms |
| signaling / network-control / oam | 500 ms | 1 % | — |
| low-latency | 400 ms | 1 % | — |
| multimedia-streaming / broadcast-video | — | 1 % | — |
| high-throughput / default | — | 1 % | — |

適格なリンクが1本も無い場合は、プロファイルの判定指標
（損失。low-latency だけ遅延）で最良のリンクをそのまま使い
ます — 品質選択だけでグループが不通になることはありま
せん。適格の反転には3回連続の評価で上限を越えることが
必要で、短いスパイクでトラフィックが動きません。導出の
全体（デバイス上で表を差し替える方法、プラグインの
`fwabf quality-requirements` CLI を含む）は
`docs/edge/phase5/phase5-multilink-node-design.md`
の §9 にあります。

カーネルデータプレーンでは、multilink は経路レベルの形を
取ります: ポリシーのルール毎にエージェントが自前の
`ip rule` とルーティングテーブル（rule 優先度 20000 以降、
テーブル 200 以降 — ルーティングデーモンが割り当てない
帯域）を所有し、VPP 形態と同じ品質適格性でルールの
プレフィックスを選択中リンクへ操舵し、再評価します。
この形に固有の差異は2つあり、隠さず明記します:
load-balancing は ECMP マルチパスとして描画されます
（カーネルはフローハッシュで分散し、VPP 形態のパケット毎
選択とは違います）。wan-rx attach を求めるルールは経路
レベルでは表現できず、プランの notes に数えて記されます。
cradle プレーンでは同じ経路レベルの形が、sync エンジンが
適用する設定文書へマージされる zebra-rs 静的経路で
操舵します（cradle の転送はカーネルポリシー経路ではなく、
zebra-rs が tee で供給する RIB を参照します）。ECMP と
wan-rx の開示は同じで、gateway の分からないリンクは
操舵できず、その旨をプランに記します。

### 4.1.1 WAN デフォルト経路と metric

パス選択ポリシーが操舵しない素の DIA 交通は、WAN
デフォルト経路候補集合から出ます。各 WAN gateway
（`gateway`／`gateway6`）、DHCP／RA／NetworkManager
学習 gateway、運用者デフォルト経路（`0.0.0.0/0`／
`::/0`、トンネルデフォルト含む）が候補となり、全て
metric で競合します。最小が勝ち、同 metric は交通を
分け合います（ECMP）。インタフェース `metric` は
IPv4／IPv6 共通の優先度です（小さい方が優先。backend
が100刻みで自動採番し、frontend の WAN 行で編集
できます）。metric の無い運用者経路は0として通常
勝ちます。metric は 2,000,000,000 未満でなければ
なりません。carrier down の候補は除外され、監視対象
WAN（`monitorInternet`）の probe が失敗すると原典と
同じく 2,000,000,000 降格され、正常な WAN が引き継ぎ、
全滅でも転送は続きます。この選択に従うのは転送 FIB
のみで、ホスト管理デフォルト経路は奪われも変更され
もしません。既存の gateway＋metric 設定は次回 apply
からこの転送デフォルトを持ちます。候補デフォルトは
OSPF／BGP へ再配布されず、DHCP／RA アドレス取得は
ホストスタックの所有のままです（agent は gateway を
学習して再描画します）。

### 4.2 QoS

QoS ポリシーは同じアプリケーション識別で分類し、サービス
クラス + 重要度をエッジのキューに対応付けます。VPP プレーン
では VPP に設定されます。カーネル／cradle プレーンでは、
エージェントがポリシーをホストの `tc` コマンドとして描き
ます: WAN インタフェース毎の HTB ツリー（TX レートのポート
クラスと5キューのリーフクラス — realtime は limit percent
で上限、データキューは重みで帯域を分け合う）、パケットの
DSCP でキューを選び送出時にその DSCP をマーキングする分類
フィルタ、RX レートで上限する ingress ポリサです。設定に
アプリケーション識別も含まれる場合、エージェントはその
ルールでトラフィックを分類し、アプリ毎の DSCP（サービス
クラスと重要度から、トラフィックマップとキューの DSCP
rewrite 経由で導出）をマーキングするため、上記のツリーが
マークを消費します。重要度別の inbound 閾値も分類済み
トラフィックに適用されます（カーネル系では nftables の
ラダー、VPP では重要度別ポリサ）。ハイブリッド
`vpp-dpdk-afpacket-wan` プレーンでは分類と DSCP マーキングは
VPP に残り、HTB ツリーは物理 WAN netdev に描画されるため、
outbound スケジューリングは数えて落とさず適用されます
（2.1.1節）。`vpp-dpdk`／`vpp-af-xdp` では数えて開示する
ままです。品質モニタのプローブは発信時に CS6 をマークし、
HTB ツリーでバルクデータの後ろにキューイングされません。アプリケーション識別が
無い場合、トラフィックマップと閾値は作用する対象がなく、
適用せずプランの notes に数えて記します。写像の全体は
`docs/edge/phase5/phase5-design.md` の設計 12.3 と 12.6 に
あります。

cradleプレーンのQoSは部分実効です：第35弾（A5、F79）でHTB上限は実効、DSCPマーキングはワイヤに出ず、逆向きpolicer区別なしと測定され、kernel同等ではなく開示制限です。同弾でfirewall deny・LAN-NAT・masqueradeはhost nftablesへ描画されるがcradle eBPF転送が迂回し（F76）、tunnel交通は平文egress（F77）、IKEv2はWANへ出ない（F78）ことも測定されました。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。

第36弾（2026-12-27）では橋渡しpunt修正を手作業でプローブしました：ガードと開示noteは設計どおり動作し（cradle上のfirewall deny／LAN-NAT／tunnel／IKEv2は名指し拒否、masquerade単独は開示付きでapply成功）、routed port宛IPv4をkernelへpuntするとmasqueradeとLAN-NATは成立しましたが、firewall denyにはfwd VRF下でのnftables iifname描画是正が依然必要で、load-balancingは分散せず、tunnel decapはpuntに届かず（F77）、IKEv2はfwd VRFでSA確立のみで内側交通は不成立でした（F78）。これはプローブであり製品合格ではありません。cradleガードはF76 punt本実装と再検証合格まで維持され、tunnel／IKEv2ガードも次段判断まで維持されます。閉鎖主張なし、未決親21件不変です。

第37弾（2026-12-27）では、ガードを検証ビルドでのみ一時解除して本実装puntを再検証しました：masquerade、punt、QoS、steering、bridge、遷移・再起動、deny、LAN-NAT 1:1、inbound deny-all、deny＋LAN-NAT併用は判定どおりPASSでしたが、port-forwardは新規F82形状欠陥でFAIL（パッチ225で修正済み、実機再検証待ち）、load-balancingは単一egressのまま、遷移漏れ窓（apply 10クラスタで未変換1,044件）は機構未確定の開示残件です。製品ガードは解除せず、deny／LAN-NAT／tunnel／IKEv2は次段判断までcradleで名指し拒否のままです。閉鎖主張なし、未決親21件不変です。
第38弾（2026-12-28、F82実機再検証、遷移漏れ窓の機構確定、F83）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；cradle（検証ビルド、deny/LAN-NATガードのみ解除）はport-forward PASS、nat1to1 PASSで未変換LAN送信元はワイヤに出ず、edgeAccessはPARTIAL；kernelはport-forward PASS、nat1to1 PASS、edgeAccess PARTIAL；AF-XDPは3形状とも交通成立だがPARTIAL。F82は3プレーンとも実機解消した。edgeAccessは指定外WANで全プレーン素通し（ACLは指定interfaceにのみ付き、他WANにinboundポリシーが無い）で、番号付けせず意味論観測として記録する。inbound deny-allを全WANへ広げるかは本人判断で、ここでは決めない。脚2遷移漏れ窓は機構がnft側と確定し、合格主張なし（1,276件、12クラスタ、各約0.185〜0.242秒、全件未変換。クラスタ中もpunt run_cntは全量継続し、nftサンプラがテーブル不在・不完全を捕捉——rebuild_nftのflush→delete→逐次再投入の窓。定常時deny実効）。パッチ227で修正済み（単一の原子的なnft -f -トランザクション）、実機再定量待ち。新規F83：AF-XDP inbound ACL撤回が毎回502 acl_del retval -142 ACL_IN_USE_INBOUND（plan順撤回が適用中のまま削除し、オブジェクトが未適用で残留）。パッチ228で修正済み（detach先行）、実機再検証待ち。VM cleanup完了、configVersion 1613、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していない（deny/LAN-NAT/tunnel/IKEv2維持）。ガード解除とedgeAccess他WAN意味論は、第39弾再検証後の次段判断である。
第39弾（2026-12-28、漏れ窓再定量、AF-XDP ACL撤回、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；脚1漏れ窓再定量PASS（deny対象UDP 500pps＋masquerade 500pps、再構築12 applyで未変換漏れ0件、masq捕捉39,924件全件変換済み、LAN送信元0、nftサンプラ4,512件でテーブル不在0——パッチ227が実機で漏れ窓を閉じた）；脚2 AF-XDP ACL撤回は撤回PASS（port-forward／nat1to1／edgeAccessとも撤回apply全て200、ACL残留なし、撤回後交通拒否——F83実機解消。edgeAccess他WAN到達607 Mbit/sは同型の意味論観測として記録し判定に混ぜていない）、outbound policy全撤回も200・残留なしだがdeny執行自体が不成立のため脚全体はPARTIAL（新規F85）；脚3回帰PARTIAL（cradle検証ビルドのdeny／LAN-NAT／port-forward／nat1to1とkernel port-forward／nat1to1はPASSで未変換egressなし。bridgeは未割当状態から入る遷移でmember L2 v4・transit v4がブラックホール（新規F84）、multilink steering＋wanNatEnabled併用ではLAN送信元のまま未変換egressし応答が配送されず不成立（新規F86、wanNat offでは成立））；脚4 multilink rules→空遷移プローブはクリーン（apply 200、ml ACL残留なし、ping回復）。F84：cradle bridgeへWAN-B未割当（link DOWN）状態から入るとbridge memberにcradle_tc/cradle_egress/XDPが付着しmember L2 v4・transit v4がブラックホールになった（ARP解決、v6/SVI成立、apply 200）。割当状態から入ると成立し、zebra-rs再起動＋applyで回復——収束が遷移履歴依存。パッチ231で修正済み（bridge memberはebpf無効を明示描画）、実機再検証待ち。F85：VPP系outbound deny ACLが生成されるがLANへ適用されずdeny対象iperfが489 Mbit/sで成立した（fw-default-allowの後続適用がインタフェースのinput ACLリストを置換）。パッチ230で修正済み（インタフェース毎単一チェーンACL、inboundも同型）、実機再検証待ち。F86：AF-XDP multilink steering＋wanNatEnabled併用でsteered egressがLAN送信元のまま未変換で出て応答が配送されず不成立だった（apply 200、開示noteなし。steeredパケットがDPO impositionでNAT44 in2outより前にfeature arcを離れるため）。パッチ232で修正済み（NAT44 output-feature変換＋fwabf arc順序固定）、実機再検証待ち。ガード解除の材料は揃った（漏れ窓0件、F83実機解消、cradle検証ビルドでdeny/LAN-NAT/port-forward/nat1to1の定常執行と撤回が成立し未変換egressなし）が、ガードは解除していない：ガード解除とedgeAccess他WAN意味論は本人判断でここでは決めず、F84をその束に含めるかも同じ判断に含む。tunnel/IKEv2ガードは維持する。VM cleanup完了、configVersion 1775、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。
第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。
第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。
第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第46弾（2027-01-01、KVMラボ、パッチ248〜249到達・触れたファイルのblob一致をorigin/main afa84f4で確認。KVMラボであり従来VM第45弾本体の代替ではなく、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残ります）は脚0〜5を判定どおり格上げなしで実施しました。脚0 LAN-NAT単独（peer返信経路assert入り）PASS、F91解消を実機確認（apply→再apply→撤回→再apply全て200、identity mappingとloopback rx FIB forwarding、ping両方向5/5（mapped宛inbound含む）、iperf outbound約1.67Gbit/s・inbound約2.22Gbit/s、変換egress捕捉、LAN-src漏れ0。wanNat=falseと重ならないmapped prefixでも成立し、撤回後残留なし）。脚1 LAN-NAT＋multilink FAIL（priority/swapともapply 200、変換egressと返信をpeerで捕捉したがping 0/5・iperf双方向不達、返信がdst LAN宛のままWANへ再egressしてループ。切り分けプローブでmultilinkポリシー単独（wanNat=false、LAN-NATなし）でも再現し、F91でもF88でもありません。F88はmultilink＋wanNat形状の別観測として分離）。脚2 nat1to1回帰・重なり形状PARTIAL（nat1to1 wanNat有効でinbound/outbound ping 5/5・iperf成立、撤回挙動も正常でF90 identity抑制は壊れていません。重なり形状ではnat1 inboundは成立する一方、nat1 inbound ACLのdeny-all tailがLAN-NAT返信を落とす併用意味論の残件で、番号付けしません）。脚3 QoS policing区別・EF PASS（EFマーキングtos 0xb8をワイヤで観測、逆方向iperf 9.78Mbit/s（設定10Mbps近傍）でviolateカウンタ増加、順方向約1.60Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、policer_input -2再発なし、撤回後残留なし）。脚4 cradleガードPASS（tunnel VXLAN／IKEv2形状ともF77／F78のfail-closed名指し拒否、configVersion不変、平文・LAN-src egressなし。他5形状も全て名指し502。別観測として番号付けせず記録：cradle DIA applyがdestination空表示のIPv6 static routeで502、未割当IF残留XDPは合格条件外で継続）。脚5 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL・mapped FIB残留なし、AF-XDP復帰、管理経路無事、最終configVersion 72、秘密混入なし）。脚1の機構はF92と番号付けしました（製品欠陥、コードと失敗プローブで機構確定：multilinkのIF inventoryにWAN分類を記録する経路が無く、classify_interfaceの呼び出しが存在せず、lcp create／multilink link行の既定で全WANがLANと分類されたため、lan-rxポリシーがWAN ingressにもattachされ、分類prefixに一致する返信がWANへ再steeringされました。kernel形式の無制限to-prefix ip ruleも同型で、cradleのstatic route形式は同型ではありません）。パッチ250でplanの型付き物理IF記録から分類し、kernel steering ruleをingress IF毎に制限します。実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

## 5. 運用ノート

### 5.1 設定 sync の挙動

バックエンドは設定を `sync-device` ジョブとして送り、
エージェントの sync エンジンがデータプレーンを収束させ続け
ます。

- **smart sync（通常）。** 望ましいリクエストセットを最後に
  適用したものとエンティティごとに diff します。変わらない
  エンティティはそのまま（データプレーンは動き続け）、
  変わったものは再適用、無くなったものは撤回します。
- **full sync** はプラン全体を適用します。バックエンドが
  `full-sync` ジョブを送ったとき、初回 sync、適用済み状態が
  failed とマークされているとき、制御プレーン／データ
  プレーンの選択が変わったとき、そして smart sync が失敗
  したときのエスカレーションとして起きます。失敗した差分は
  まず前のプランを全体に再適用してロールバックし、それも
  失敗した場合にだけ、望ましいセットの full sync へエスカ
  レーションします。
- **インタフェース名はデータプレーンに対して解決します**
  （そのインタフェースダンプとエージェント自身の記録）。
  ホストの命名規則から推測することは決してありません。
  変換は解決の後に行われます。

### 5.2 エッジ上の状態とログ

エージェントが永続化するものは全て状態ディレクトリにあり
ます（既定 `/var/lib/reflexion-agent`。エッジのユニットは
systemd の `StateDirectory` を指す `REFLEXION_AGENT_STATE`
を export し、エージェントはそれに従うため、ディレクトリ
名を変えても両者は一致し続けます）。

| ファイル | 内容 |
|---|---|
| `machine-id` | 登録に使うマシン identity |
| `identity.json` | 発行されたデバイス identity／トークン（モード 0600） |
| `applied.json`（+ `applied-staging.json`） | sync エンジンの適用済み状態: 最後に適用したリクエストセット、それが生成したプラン、failed フラグ、multilink ラベルレジストリ |
| `current.json` / `previous.json` / `staging.json` | `status` / `rollback` の背後にあるトランザクション設定スナップショット |
| `plan-current.txt` | ファイルターゲットの場合: 現在適用中のプランテキスト |
| `ui-interfaces.json` | ローカル Web UI のインタフェース編集セット（`/etc/netplan/60-reflexion-ui.yaml` の生成元） |
| `ui-password` | 任意: ローカル Web UI の管理パスワード（`REFLEXION_UI_PASSWORD` の代替） |
| `name-book.json` | エージェントのインタフェース記録: 登録 `dev_id` からインタフェース名（と VPP 名から `sw_if_index`）。カーネル系プレーンは不在レコードだけをライブインベントリからシードし、既存レコードは上書きしない。`REFLEXION_INTERFACE_MAP=dev_id=name,…` は起動時に明示マッピングをシードする（dev_id を導出できないラボ veth ペアの束縛方法。管理インタフェースを名指しするマッピングは拒否） |
| `upgrade.json` | 自己アップグレードの監査記録（5.4節）：フェーズ、目標版数、試行・拒否・ロールバックの履歴 |
| `default-route-runtime.json` | デフォルト経路 runtime overlay：観測者が記録した link-monitor 判定・carrier 状態・学習 DHCP／RA gateway。sync engine が候補選択へ畳み込む（4.1.1節） |

エージェントは stderr にログを出します。エッジのユニットの
下では systemd ジャーナルです（`journalctl -u
reflexion-agent`）。`reflexion-agent status` コマンドは登録
状態と適用済み設定の版数を表示し、`reflexion-agent
rollback` は前の設定スナップショットを復元します。

### 5.3 現在の既知の制限

- エッジデータプレーンの実トラフィック検証（トラフィック下
  の multilink 転送、物理 NIC での DPDK、キャリアダウン時の
  フェイルオーバー）は Phase 6 で、現時点では単一VM netns
  範囲です。正確な弾の境界は `README.md` のプロジェクト
  状態と互換マトリクスを参照してください。
- WAN デフォルト経路候補（4.1.1節）は、AF-XDP 静的
  候補中核が実機検証済みです（Phase 6 第25弾：metric
  順序／swap、ECMP、link-local gateway6、ホスト main
  既定経路不変）。carrier／monitor 作動、kernel 未存在
  テーブルの初回 apply、学習 gateway 取り込み、
  Tunnel 非再帰、プレーン切替残留は第26〜第27弾で
  PASSし、cradle IPv4 も `fwd` VRF で PASSしましたが、
  冷状態 IPv6 は第27弾に続き第28弾でも F68 継続で
  FAILしました。パッチ199の tc flower punt
  フィルタは描画されますが cradle の tcx ingress
  attach の後ろにあり、neighbor solicitation に
  届きません（一致条件ではなく順序の問題。
  bpftool による確定は未取得）。第28弾では新規
  F69（2回目以降の apply が全て502、撤回含む。
  パッチ201でコード修正済み、実機再検証待ち）も
  出て、脚3・4と直接 deb フォールバックは
  未実施です。実機再検証は第33弾で実施し、残件は第34弾メンバー間L2脚で証明済み（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（本人決定2026-12-26：switch意味論受容、メンバー隔離は実装しない）（第33弾：脚1 F74 PARTIAL、transit中核は実機成立——SVI echo・client1⇔client2 transit IPv4／IPv6双方向全て5/5（撤回・再apply後も）、iperf約338／296 Mbit/s sender SUM、WAN-A L3 hopでTTL／hlim減衰、パッチ214 datapath実効はtransit中核について証明済み——も、LAN ARP request 1件・NS 1件がもう一方のbridgeメンバー（wan-b）へfloodし「LAN ARP／NS漏れなし」条件未達。脚2 MLD PARTIAL／未証明、広窓（join・query注入・遅延待ち）でもkernel生成report捕捉なし、crafted reportはLAN捕捉・WAN放出なしの補充のみ。脚3 RA PARTIAL／未証明、形状内にRA daemon不在、RSはLAN捕捉・RA応答なし・WAN放出なし。脚4直接deb未実施、apt候補がピンと一致しフォールバック経路を通っていない。脚5 F75 VLANは制限記録のみで再検証脚なし。VM cleanup完了configVersion 1129。漏れコピーはpunt後kernel bridge floodingと判定（確定に近い。cradle XDPはplain bridge BUMをfloodせずピン留め逆アセンブルで確定、TC l2_switchへはpuntのTCX_PASSがtcx chainを終了させるため到達しない）。BUMを全メンバーへfloodするのはVPP bridge domain・cradle L2_MEMBERS・kernel bridge三面共通のswitch意味論であり、漏れなし条件はswitch意味論では原理的に満たせず、メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（datapath変更なし）。第33弾のホスト発BUM非漏れ1件は第34弾で再現せず、ホスト発BUMは両メンバーへ到達しました。F75は制限明記のみで修正未着手、VLAN本実装時判断）。平易に言うと、cradleではbridge SVIアドレスはneighbor discoveryに応答し、SVI宛交通もbridge経由transit交通も実機で成立しました（パッチ214はtransit中核について証明済み、第33弾）。ただしLAN ARP／NSはswitch意味論どおり他bridgeメンバーへfloodします。本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済み（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）で、datapath変更は行っておらず、F74は閉じました。VLAN taggedローカル宛unicastは制限として記録済みです（F75）。cradle では同一
  link-local nexthop が畳まれ、候補デフォルトは
  OSPF／BGP へ再配布されず、link-monitor 判定は probe
  が WAN ホスト netdev に束縛できる場合のみ作動し、
  PPPoE は候補を導出しません。zebra-rs では BGP
  再配布は `connected` 描画のため、FRR 形式と違い
  kernel 経路は再配布されません。
- ハイブリッド `vpp-dpdk-afpacket-wan` プレーン（2.1.1節）は
  実装済みですが実機未検証です。HTB ツリーが実トラフィック下
  で実際にスケジュールするか（トンネル形式毎の外側ヘッダ
  DSCP マーキング含む）、撤回と再起動永続化、性能上限は
  Phase 6 ランブック P6-22／登録簿 ED-18a.3–a.5 です。性能
  数値は主張しません。
- cradle の multilink 操舵は実装済みですが（4.1 節）、
  実転送挙動（出口デバイスが eBPF ポートでない
  トンネルリンク含む）は Phase 6 検証で未観測です。
- フロントエンドのフィールド単位エディタはゴールデン
  マスターの宣言フィールドをモデル化します。仕様自体が
  自由形式とする部分木（QoS の outbound／inbound、ポリシーの
  classification、購入済みアプリの configuration）は個別
  コントロールではなくフォーム内の JSON として編集します。

### 5.4 agent ソフトウェアのアップグレード

agent は backend の指示で自己アップグレードします。ホスト OS
はこの機構ではアップグレードしません。必要なレイアウトは
Edge Ansible が導入します：
`/usr/local/lib/reflexion-agent/versions/<version>/` 配下の
版数付きバイナリ、その隣の `current`／`previous` シンボリック
リンク、そして systemd が agent を起動する際に経由する
launcher コピー（`reflexion-agent-launcher`、アップグレード
では置き換わりません）です。

デバイスをアップグレードするには、目標版数とエッジ tarball
の SHA-256（リリースの `SHA256SUMS` から）を載せた
アップグレードスケジュールを POST します：

```sh
curl -X POST "$BACKEND/api/devices/$DEVICE_ID/upgdSched" \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"version": "0.2.0", "sha256": "<SHA256SUMS の hex>"}'
```

`"date": "2026-12-20T03:00:00Z"` を加えるとスケジュール実行
になります（各デバイスは最大5分のジッタを加えるため、
フリートがリリースホストに殺到しません。予定時刻にオフライン
だったデバイスは再接続時にアップグレードします）。一括経路
（`devices: [...]` 付きの `POST /api/devices/upgdSched`）も
同じフィールドを受け付けます。日付だけのスケジュールは従来
動作のままです（保存のみ、キューなし）。

デバイス側で起きること：

1. backend は原典の `upgrade-device-sw` ジョブをチェックサム
   拡張付きでキューします。**認証済みデバイスチャネル経由で
   届くチェックサムが信頼の錨**です。agent は
   `reflexion-edge-<version>-x86_64-unknown-linux-gnu.tar.gz`
   をリリースベース（既定はプロジェクトの GitHub Releases。
   指示内の `releaseBase` またはデバイス側の
   `REFLEXION_RELEASE_BASE` で上書き可）からダウンロードし、
   backend がピン留めしたハッシュと一致しない tarball は
   拒否します。ダウンロード元を支配するだけではバイナリを
   差し替えられません（backend も支配しない限り）。
2. 実行中版数より新しくない目標は拒否します（意図的な
   ダウングレードは `"force": true`）。配置したバイナリは
   `current` になる前に、起動して目標版数を報告しなければ
   なりません。差し替え自体はシンボリックリンクの rename
   です。
3. launcher が新 agent を起動してヘルスゲートします。
   ヘルスウィンドウ（`edge_upgrade_health_secs`、既定300秒）
   内に再接続して backend のポーリングに応答しなければ
   なりません。起動時クラッシュや再接続タイムアウトでは
   `previous` を復元して再起動します——運用者の操作なしに、
   デバイスが取り残されることはありません。
4. 全ての試行と結果——受理、拒否（チェックサム、
   ダウングレード）、失敗、ロールバック、コミット——は
   `upgrade.json` に記録され、ローカル UI の Home に表示され、
   統計応答で backend へ報告されます（デバイス文書の
   `upgrade` フィールドで見えます）。

フリート全体のアップグレード順序は
[compatibility.ja.md](compatibility.ja.md) の互換ウィンドウに
従います：同じマイナー系は自由、移行中は1マイナー違いまで
（backend 先行、次に agent）、それ以上は不可。実デバイスでの
アップグレードはまだ実行されていません。初回と強制
ロールバック訓練は Phase 6 検証に属します。

### 5.5 SQLite ストアのバックアップと復旧

この節は SQLite 組み込み形態向けです（PostgreSQL 形態は
PostgreSQL 自身のバックアップ道具を使ってください。下記の
秘密鍵の範囲は両形態に当てはまります）。

**範囲。** バックアップはデータベース**とトークン秘密鍵**
です。生成秘密鍵の経路では、データベースファイルの隣の
`reflexion-secrets.json`（モード 0600、1.1 節参照）がそれに
当たります。これなしにデータベースだけ復旧すると
バックエンドが新しい秘密鍵を生成し、未失効のユーザー
セッションと未使用のデバイス登録トークンは全て検証できなく
なります。Ansible／環境変数の経路では秘密鍵はモード 0600 の
EnvironmentFile（または vault）にあります — 同じ注意で
バックアップしてください。データベース自体にもデバイス
トークンとパスワードハッシュが入っているため、バックアップ
一式を秘密情報として扱ってください（モード 0700 の
ディレクトリ、チェックサム、秘密鍵ファイルと同じ取り扱い）。

**オンラインバックアップ。** データベースは WAL モードで
動作するため、最近のコミットは本体ファイルの隣の
`reflexion.db-wal` にあることがあります。稼働中の
データベースを素の `cp` でコピーしてはいけません。WAL を
取りこぼしたり、書きかけのページを掴んだりします。
バックエンドを止めずに、SQLite 自身を通して一貫した
コピーを取ってください：

```sh
DB=/var/lib/reflexion/reflexion.db
BACKUP=/var/backups/reflexion/reflexion-$(date +%Y%m%d%H%M%S).db
install -d -m 0700 "$(dirname "$BACKUP")"
sqlite3 "$DB" ".timeout 30000" "VACUUM INTO '$BACKUP';"
chmod 600 "$BACKUP"
sqlite3 "$BACKUP" "PRAGMA integrity_check;"   # ok と出ること
cp -p /var/lib/reflexion/reflexion-secrets.json "$(dirname "$BACKUP")/"
sha256sum "$BACKUP" > "$BACKUP.sha256"
```

`VACUUM INTO` は（WAL の内容を含め）トランザクション的に
一貫したスナップショットを、バックエンドを止めずに書き
ます。宛先は事前に存在してはいけません。`sqlite3` CLI は
管理 Ansible が SQLite 分岐で導入します。手作業導入では
ディストリビューションの `sqlite3` パッケージを入れて
ください。バックアップはサービスユーザ（または root）で
実行し、所有者のみ読めるデータベースと秘密鍵ファイルが
読めるようにし、バックアップディレクトリの権限は 0700 に
保ってください。

**整合性チェック。** バックアップに対して（上記のとおり）、
また定期的に稼働中データベースに対して実行します：

```sh
sqlite3 "$DB" ".timeout 30000" "PRAGMA integrity_check;"
sqlite3 "$DB" ".timeout 30000" "PRAGMA foreign_key_check;"
```

前者は正確に `ok` とだけ、後者は何も出力しないのが正常
です。それ以外はファイルが壊れています — 合格する最新の
バックアップから復旧し、壊れたファイルは上書きせず診断用に
残してください。

**復旧訓練。** 必要になる前に練習してください。実復旧でも
手順は同じです：

1. まずバックアップを検証します：`sha256sum -c`、次に
   バックアップファイルへの `PRAGMA integrity_check;`。
2. バックエンドを止めます（`systemctl stop
   reflexion-backend`）。差し替え中は何もデータベースを
   開いていてはいけません。
3. 現在のデータベース**とその付随ファイル**を退避します
   （まだ削除しません）：
   `mv reflexion.db reflexion.db.pre-restore`、`-wal` /
   `-shm` がある場合も同様に。旧データベースの残った
   `-wal` を復旧したファイルと組み合わせてはいけません。
   またクラッシュ後に、データベースを開く前に `-wal` を
   消してはいけません。中にあるコミット済みトランザクション
   が失われます。
4. バックアップをサービスユーザ所有・モード 0600 で
   データベースとして配置し、`reflexion-secrets.json` を
   隣にモード 0600 で復旧します（より広いモードは設計上
   起動を拒否します）。Ansible／環境変数の経路では、
   EnvironmentFile の秘密鍵がバックアップ時点のものと
   合っているか確認してください。
5. バックエンドを起動して確認します：待ち受けが始まり、
   運用者ログインが成功し、デバイス一覧が読み込め、接続中
   デバイスが再び統計を報告すること。それから初めて
   `.pre-restore` ファイルを削除します。

古いバックアップの復旧は、古いデバイストークンと設定
バージョンの復旧でもあります。バックアップ後に登録した
デバイスは再登録が必要で、バックアップ後に適用した設定は
次の apply で復旧状態から再投入されます。これは時点復旧の
想定された意味論であり、破損ではありません。

### 5.6 デバイストークンのローテーション

登録済みデバイスは、管理チャネルを認証するデバイス毎の
トークン（エッジ上の `identity.json`、モード 0600）を
保持します。そのトークンが露出した可能性がある場合
（ログ、スクリーンショット、サポートバンドルへの貼り付け
など）は、デバイス詳細画面（**Rotate device token**、
続けて確認）または API からローテーションします：

```sh
curl -X POST "$BACKEND/api/devices/$DEVICE_ID/rotate-token" \
  -H "Authorization: Bearer $TOKEN"
```

応答（HTTP 202）はローテーションのメタデータ
（`status`、`rotationId`、`connected`）のみで、トークン
値を含むことはありません。新しいトークンはバックエンドが
生成し、デバイスの認証済みチャネル経由でのみ配送されます。
デバイスドキュメントはトークンを一切含まなくなり、汎用の
デバイス更新で設定することもできません。

ローテーションでデバイスが詰まらないよう選んだ意味論：

- **接続中デバイス：** agent が新しいトークンを受け取り、
  原子的に永続化し、確認応答して、それで再接続します。
  その再接続でローテーションが完了し、以降旧トークンは
  拒否されます。配送が確認された時点で、旧トークンを
  提示する新規接続は既に拒否されます。
- **オフラインのデバイス：** ローテーションは `pending` の
  ままとなり、デバイスが次に接続してそのチャネルで
  ローテーションを受け取り、新しいトークンで再接続する
  まで旧トークンが有効です。pending 中の再要求は同じ
  ローテーションを再利用し、別のトークンを発行しません。
- **配送失敗**（ローテーション verb を知らない古い agent
  など）ではローテーションは pending のままで旧トークンが
  有効であり、配送は次回接続時に再試行されます。
  デバイスドキュメントの `tokenRotation` フィールドに
  状態と直近の配送エラーが表示されます。

重なり期間は明示的な代償です：**ローテーション完了まで、
漏れた旧トークンは使用可能なままです。** 接続中デバイス
ではその窓は数秒です。オフラインのデバイスでは再接続
まで続きます——それが許容できない場合は、デバイスの
承認を取り消すか削除して旧トークンを即座に遮断して
ください（その場合、復帰には再承認、削除後は再登録が
必要です）。デバイスがローテーションを確認したのに
再接続しなかった場合（その間に identity を失った場合）は、
オフラインの間にローテーションを再度投稿してください：
同じ pending トークンが次回接続時の配送用に再武装されます。

### 5.7 LTE／WiFi インタフェース（NetworkManager）

LTE／WiFi デバイスはカーネル所有です。agent 自身は
モデム固有ツールを持ちません。挙動は、インタフェースの
管理モデルに `configuration` があるかどうかで決まります。

- **configuration 無し**：素のホストインタフェースとして
  設定します（静的アドレスとリンクアップはホスト `ip`
  コマンド、DHCP はデバイス自身で取得）。
  NetworkManager は関与せず、導入も不要です。
- **configuration 有り**（WiFi バンド設定、または LTE の
  APN／資格情報）：NetworkManager 経由で bring-up します。
  WiFi はアクセスポイント接続（バンド・チャネル・SSID・
  WPA/WPA2-PSK・SSID 隠蔽）、LTE は GSM ベアラ接続
  （APN・ユーザー／パスワード・SIM PIN・PPP 認証方式・
  経路メトリック）になります。アドレス付けも同じ接続に
  乗ります（ファミリ毎に DHCP／静的／無効）。agent が
  `ip` コマンドでも同じデバイスを設定することは
  ありません。

NetworkManager の導入は Edge Ansible の opt-in
`edge_networkmanager=true` で行います。playbook は導入と、
ホストの他インタフェースに接続を勝手に作らない drop-in
の描画（指定管理インタフェースは unmanaged）と、
ユニット起動を行います。NetworkManager の無いエッジへ
LTE/WiFi configuration を適用すると、不在とその変数を
名指しして失敗します。他の設定には影響しません。

所有権の規則：agent が作成・再作成・削除するのは自前の
接続のみで、名前は `reflexion-<dev_id>-wifi`／
`reflexion-<dev_id>-gsm`、記録は agent 状態ディレクトリの
`nm-connections.json`（0600）です。同名でも agent が
作っていない接続は採用せず apply を拒否し、管理
インタフェース束縛の指定接続は無条件に拒否します。
モデルで configuration を無効化（両バンド off、LTE
`enable: false`）するかインタフェースを削除すると接続は
撤回されます。WiFi PSK、APN パスワード、SIM PIN が
plan テキスト・注記・ログに出ることはありません。

適用せず注記するモデルフィールドが2つあります。WiFi
`region`（カーネルの規制ドメインは接続毎ではなく
ホスト全体のため、ホスト側で設定してください）と
`operationMode`（バンドのみで表現し、バンド内の PHY
世代はドライバの選択）です。
