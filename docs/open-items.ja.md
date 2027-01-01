# reflexion 未決事項一覧

reflexion について、先送り・未決・未実装・原典 flexiWAN との意図的な差異・
実装済みだが未検証のものを集約した登録簿です。英語版
`docs/open-items.md` が根拠（ファイル名・節・行）を含む正本で、本書は
その日本語要約です（項目 ID は共通）。

集約日: 2026-12-05。出典は PLAN.md 全節、リポジトリ内ドキュメント
（architecture / internal-design §4 CLI パリティ表 / user-guide /
LICENSING / Phase 5 設計・multilink 設計 / golden-master-decisions）、
第一者ソースのマーカー grep、および flexiWAN 6.5.1 ドキュメントの
全ページ走査（ドキュメントサイト側の COVERAGE.md）です。

件数: Backend 1、Frontend 1、Agent 2、Edge・データプレーン 7、
Multilink 3、運用・デプロイ 7、プロジェクト・ライセンス 0、合計21件
（2026-12-06 に PP-01／PP-03／PP-06 を解決済みへ移動し、PP-05／PP-08 を
クローズ、PP-09 を追加。同日 BE-02、BE-04、BE-07、BE-06、AG-02、ED-06、
ML-05、AG-01、ED-01、ED-12、ML-07、OP-02、FE-04 も解決済みへ移動。
2026-12-07 に ED-13 も解決済みへ移動し、ED-03 は nat44/ikev2/vrrp の
生成クライアント実装により QoS／LAN-NAT の判断事項へ縮小。さらに同日
パッチ45で LAN-NAT 半分を自前プラグインで解決し、ED-03 は QoS の判断
のみに縮小。2026-12-08 にパッチ46で ED-03 残件の調査と対処方針を
設計書 §11.8 に記録し、ED-03 は方針への本人の確認待ちのみとなった
（ED-03 自体は未決のままなので件数は43で不変）。同日に本人が §11.8 の両推奨を確認し、パッチ47で
QoS 半分（縮退適用）、パッチ48で replay 窓の CLI 行を実装したため、
ED-03 は解決済みへ移動した（合計43→42件、Edge・データプレーン
13→12件）。同日パッチ49で BE-03 を解決し（生成 OpenAPI の CI diff が
稼働。Backend 3→2件）、ED-18（カーネル tc ホップ経由の VPP プレーン
送出スケジューリング案。提案のみ・未設計）を追加した
（Edge・データプレーン 12→13件、合計42件で不変）。
同日パッチ51で PP-02 を本人の回答により解決（プロジェクト・
ライセンス 4→3件、合計41件）。同日パッチ52で PP-04（golden master
の整形）を解決（プロジェクト・ライセンス 3→2件、合計40件）。
同日パッチ53で AG-03（Checker の安全範囲 auto-fix）を解決
（Agent 7→6件、合計39件）。2026-12-09 にパッチ54で AG-04
（UI の TLS なし）を解決（Agent 6→5件、合計38件）。同日パッチ55で
AG-05（`configure` ツリー未実装）を、router 分岐を sync エンジン
経由で実装して解決（Agent 5→4件、合計37件）。同日パッチ56で
AG-06 の applications 部分（ハイブリッド方式の applications
サブシステム）を解決し、残りの2つ（LTE/WiFi の所有、接続回復
ウォッチドッグ）を新項目 AG-10 に分離（Agent 4件、合計37件で不変）。
同日パッチ57で AG-07（`cli` の実デーモン注入、YAML テンプレート、
デーモン `-c`/`-d` の読み込み、fwdump プローブの全数再現と
保持3世代）を解決（Agent 4→3件、合計36件）。同日パッチ58で
AG-08 を本人のカーネル委任の決定と、それに伴う挙動の整合により
解決し（モデム対応を実装したのではない）、AG-11（カーネル所有
インタフェース向けの NetworkManager チャネル。同じ決定で使用は
許容され、具体的な bring-up の必要が生じた時点で着手する項目
として登録）を追加（Agent 3件、合計36件で不変）。
同日パッチ59で AG-10（接続回復ウォッチドッグ）を、sync エンジン
経由で前回適用済み設定へロールバックする形で実装して解決
（Agent 3→2件、合計35件）。同日パッチ60で ED-07 の QoS 半分
（Kernel／Cradle プレーンの tc HTB 写像。phase5-design §12.3）を
実装して解決し、カーネル版 multilink の精密な設計提案を §12.3 に
記録したため、ED-07 は multilink に絞って開いたまま、合計35件で
不変。同日パッチ61で ED-07（カーネル版 multilink）を、本人の
実装決定と §12.3 の提案方向での3判断点の確定により実装して
解決（Edge・データプレーン 13→12件、合計34件）。cradle の
multilink 残件は ED-08 に畳んだ。同日パッチ63で ED-10
（カーネル系 IKEv2 の strongSwan 化と、VPP 系 IKEv2 の
証明書配置）を解決（Edge・データプレーン 12→11件、
合計33件）。2026-12-10 にパッチ64で ED-11（アプリ
ケーション識別: 分類＋マーキングのループを reflexion
自前の機械の中で閉じる実装 — VPP 系は上流 classify
ポリサ、カーネル系は nftables の分類チェーンと色
ラダー）を解決（Edge・データプレーン 11→10件、
合計32件）。同日パッチ65で ED-15（リンクモニタ:
fork の半構築機能を reflexion 側で補完 — 変換 verb、
プランに載る定義／アタッチモデル、プローブ実行時、
fork 自身の報告形状）を解決（Edge・データプレーン
10→9件、合計31件）。同日パッチ66で ED-16（Edge
Loopback の運用者向け機能化: 全プレーンでの変換層の
`loopback:<n>` 描画と原典の OSPF 広告、api-client の
フィールド、Frontend の追加／削除節）を解決
（Edge・データプレーン 9→8件、合計30件）。同日パッチ67で
ED-17（AI ネットワークヒーリング: 原典の機構は
マーケティング名を冠した backend の閾値自動化であり、
reflexion 側の対応物は ML-07／ED-15 の信号に対する
opt-in・ポリシー駆動の agent 側エンジン）を解決
（Edge・データプレーン 8→7件、合計29件）。
同日パッチ68で ML-02（IPv6 multilink: 原典が
IPv4 のみのところを広げた reflexion 拡張として
実装 — プラグインの ip6 経路、agent の v6 表面と
ICMPv6 プローブ、カーネルの `ip -6` 操舵）を
解決（Multilink 5→4件、合計28件）。
同日パッチ69で ML-03（ポリシー単位の品質要件
オーバーライド: fork のポリシーモデルにも原典
agent にもポリシー単位の数値閾値が無いことを確認
したうえで reflexion 拡張として実装 — クラス
プロファイルへの部分マージ、プラグイン API／CLI
の純追加、agent の設定、カーネル操舵）を解決
（Multilink 4→3件、合計27件）。
2026-12-11 にパッチ70で ML-06 を本人の決定により
見える制限として開いたまま記録（文書のみ、件数は不変）。
同日パッチ71で FE-02（緩い型コレクションのフィールド単位
エディタ: ゴールデンマスター由来のフィールド仕様、
未モデルフィールドをそのまま保持するドラフト編集、
自由形式の部分木はフォーム内 JSON、書き込み
エンドポイントの無いものは読み取り専用詳細）を解決
（Frontend 3→2件、合計26件）。
同日パッチ72で FE-05（管理ダッシュボード3画面 —
ネットワーク接続性、世界地図、トラフィック PPS/BPS —
既存の読み取りのみで実装: デバイス文書＋トンネル一覧、
タイルサービスも海岸線も使わない自己完結の正距円筒
座標プロットへのデバイス `coords` 描画、デバイス毎の
保存統計をクライアント側で集計したインライン SVG
チャート）を解決（Frontend 2→1件、合計25件）。
同日パッチ73で PP-07（リリースノートと互換マトリクス:
項目規律とプレリリース状態をコンポーネント毎に事実として
記録した `CHANGELOG.md`、バージョニング方式・flexiWAN
ベースライン・ピン留め版数・検証状態付き制御／データ
プレーン対応表・既知の制限要約を持つ
`docs/compatibility.md`、いずれも日英）を解決
（プロジェクト・ライセンス 2→1件、合計24件）。
同日パッチ74で PP-09（ドキュメント用スクリーンショット:
架空データを入れたローカルデモスタックに対する管理
フロントエンドと agent ローカル UI の12画面を 1440×900
統一ビューポートで撮影し、`docs/images/` に置いて
user-guide 日英から参照）を解決
（プロジェクト・ライセンス 1→0件、合計23件）。
同日パッチ75で CI が捕まえた backend e2e ビルド破損
（パッチ57の `machine_id_override` 追加で backend テスト
ターゲットがコンパイル不能になっていた。pre-commit フックは
パス依存先の変更で依存側クレートもゲートするようになった）
を修正（未決項目ではなく件数不変）。同日パッチ76で OP-06
（本番トークン秘密鍵の供給: 明示設定されたプレースホルダの
起動拒否、初回生成のモード 0600 永続化、前任キー用
ローテーションスロットの管理 Ansible 配線）を解決
（運用・デプロイ 8→7件、合計22件）。2026-12-12 にパッチ77で
OP-07 のダウンロード配布半分（タグ起動のリリース tarball＋
SHA256SUMS＋来歴アテステーション、dispatch ドライラン付き）を
実装し、OP-07 はインストール媒体／仮想アプライアンス
イメージへ縮小（件数は22件で不変）。2026-12-12 にパッチ80で
BE-05（SQLite 単体形態の運用・規模検証）を解決（負荷実測で
上限を明示し、実測で見つけた欠陥を制限し、オンライン
バックアップ／復旧手順を訓練実行。Backend 2→1件、合計
22→21件。管理 Ansible の初回実地実行は OP-03 の残件で
あって BE-05 の残件ではない）。
Edge 側の大部分を塞いでいた **ED-01**（汎用実 PlanTarget の不在）は
パッチ39で解決し、残るのは実 VM での実地実行（ED-02）です。

凡例: 「解除条件」は項目を閉じる最小の一手。`intentional-deviation`
は意図的な差異（再発見防止のため記載）。

**クローズ規則（パッチ83、2026-12-13 本人指示）：必須変種の
部分集合では、どの項目も閉じません。** 複数のデータプレーン変種
（kernel、VPP+AF-XDP、VPP+DPDK、cradle）、制御プレーン形態
（FRR、zebra-rs）、その他の形態（iOS と Android、PSK と証明書等）
で合格が必要な項目は、必須変種毎に文字付きサブ項目を持ち、
各自が合格状態を持ちます。親項目は必須サブ項目全件が合格した
時だけ閉じます。真に該当しない変種は**理由付き N/A** として
列挙し、黙って落としません。N/A の新設・解除は、対応する主張の
縮小を伴う本人の決定記録によります。部分進捗は合格した
サブ項目に対して記録し（「ML-01a 合格。ML-01 は開いたまま」）、
親のクローズや無条件の縮小としては記録しません。2形態が
*代替*であって両方必須でない場合（ED-18、OP-01）はその旨を
明記します。その場合、親は一方が完了し**かつ**他方が決定により
置換済み／N/A と記録された時に閉じます。

件数：見出し件数は**親項目を1件として数えます**（21件）。親が
この登録簿が従来数えてきた判断・クローズ単位であり、単位を
変えると件数の履歴が壊れるためです。サブ項目は親の下の合格
ゲートとして項目内に追跡し、見出しには加えません。一部
サブ項目が合格した親は、最後の必須サブ項目が合格するまで
未決1件のままです。鏡像サブ項目（ED-04 は ED-02f、ED-14 は
ED-02d、ED-05 は ED-02g の鏡像、ML-01 は ED-02b と重複）は
証拠実行を共有します。鏡像があるのは、どちらの親も他方の
文言だけで閉じられないようにするためです。

パッチ83（2026-12-13）は主張を変えず何も閉じていません。本登録簿と
Phase 6 ランブックを監査し、複数変種を要する項目を1変種の合格で
閉じる／縮小できる箇所を洗い出し、上記規則と変種毎サブ項目を
追加しました。件数は親21件のままです。

パッチ97（2026-12-13）は本人の指示で ED-18a の設計を記録しました
（`docs/edge/phase5/ed18-wan-af-packet-tc-design.ja.md`、日英）:
WAN af-packet＋tc HTB、LAN は DPDK 維持、判断点 D1–D9 を本人向けに
分離し、子項目 ED-18a.1–a.5 を提案。設計のみで実装は go-ahead 待ち。
子項目合格なし（a.1 は設計記録でありトラフィック合格ではない）。
件数は親21件のままです。
パッチ101（2026-12-13）は本人の go-ahead で ED-18a 実装手順1
（設計 §7.1）を着地させました: D1–D3 と D5–D8 は推奨通り決定、
D4 は推奨に反して決定（性能優先——tso/gso/gro は有効のまま、
GSO 会計歪みを受容、選択は配備に明示）、D9 は計測脚へ先送り。
決定記録は設計 §9 末尾（日英）にあります。手順1はプレーン同一性
（`DataPlane::VppDpdkAfPacketWan`、`vpp-dpdk-afpacket-wan`）と
Edge Ansible 表面（インタフェースリスト、startup 描画、ホスト
準備、拒否 §4.3 項目1–3・6、起動後バイパス検証、teardown）です。
QoS HTB 描画は手順3のため、スケジューリング行は数えて落とした
まま全プランで開示されます。子項目合格なし（a.2 は手順1–4 が
要る）、実機主張なし。件数は親21件のままです。
パッチ102（2026-12-13）は ED-18a 実装手順2（設計 §7.2）を
着地させました: `af_packet_dump` 経由の WAN 名前解決
（dev_id → 物理 netdev → sw_if_index → VPP 名、綴りを仮定しない）、
インタフェースリストの agent unit 配線
（`REFLEXION_AF_PACKET_WAN_INTERFACES`）、部分適用前の実ターゲット
事前検査——リスト／設定照合（§4.3 項目4）、列挙 netdev の存在・
admin-up・グローバルアドレス無し（項目5）、管理除外、af-packet
インタフェースの VPP 内存在、qdisc バイパス無効の証明、列挙
netdev への `tc` 応答。失敗は全て名指しで拒否します。手順2は
手順1のバイパス証明も訂正しました: ピン留め VPP に
`show host-interface` コマンドは無く `af_packet_details` は
flags を持たないため、証明は `show hardware-interfaces` 詳細
（同一性行＋有効機能リスト、上流綴り `qdisc-bpass-enabled`）を
agent と Ansible verify の両方で読みます。QoS HTB 描画は依然
手順3です。子項目合格なし、実機主張なし。件数は親21件のままです。
パッチ103（2026-12-13）は ED-18a 実装手順3（設計 §7.3）QoS HTB
描画を着地させました: af-packet WAN インタフェースに束縛された
ポリシーはパッチ60のツリー（ルート 1:1 は TX レート、リーフ
1:10–1:14、realtime は rate=ceil=TX×limit%、データは
rate=TX×weight/合計・ceil=TX、DSCP キーのフィルタ、bestEffort
がデフォルト）を物理 netdev 上のホストコマンドとして描画し、
tc pedit 断言も tc ingress qdisc も付けません。その
スケジューリング行は適用され数えて落とさず、af-packet でない
インタフェースに束縛された行は数えて開示する従来通りです。
事前検査はプランの tc 行も部分適用前に判定します（列挙物理
netdev のみ、ingress なし、pedit なし）。プローブ DSCP 確認
（§3.8）では品質モニタのプローブが無マーク（DSCP 0、
best-effort クラス）であることが判明し、プローブソケットは
発信時に CS6 をマークするようになりました。ポリシー設定値の
書き換えによる留保と VPP egress マークでの生存は ED-18a.3 の
実機項目であり、トンネル形式毎の外側ヘッダマーキングも同様
です（伝播しないことが判明している形式は無いため注記はまだ
数えません）。子項目合格なし（a.2 は手順1–4 が要り、4手順中
手順1–3が着地）、実機主張なし。件数は親21件のままです。
パッチ104（2026-12-13）は ED-18a 実装手順4（設計 §7.4）
撤回＋ウォッチドッグを着地させました。HTB ツリーは正式に
再構築管理の収束です——旧・新プランのインタフェースは
root＋ingress qdisc を除去してから再構築され、ポリシー除去は
ツリーを除去し、本変種へ入る／離れる full 適用はどちらの
プランも tc 行を持たない場合でも列挙 WAN netdev 全てを収束
させ（孤児ツリーは生き延びません）、管理インタフェースは
決して撤去対象にならず、部分再構築失敗は適用が硬く失敗する
前に前ツリーを復元します。Ansible プレーン切替再実行は列挙
netdev から HTB qdisc を除去し、vfio WAN 除外はハイブリッド
プレーンでのみ描画されるため、旧 WAN デバイスを
`vpp_pci_devices` に再列挙すれば束縛が復元します。VPP
ウォッチドッグは保存されたハイブリッドプランの af-packet
インタフェースを名前で期待し、それ無しに（またはバイパス
有効／未証明で）戻る VPP は名指し `af-packet-unverified`
エラー状態で部分復元を試みず、その復帰が事前検査でバイパスを
再検証する復元を解放します。手順1–4の4手順全てが着地した
ため a.2 の実装証拠は完了します。本パッチは子項目合格を
記録せず、実機主張もしません（a.3–a.5 は Phase 6、手順5
文書／ランブックが残ります）。件数は親21件のままです。
パッチ105（2026-12-13）は ED-18a 実装手順5（設計 §7.5）
文書とランブックを日英で着地させました。ユーザーガイドに
ハイブリッドプレーン節（`vpp-dpdk`／`vpp-af-xdp`／`kernel`
に対する選択条件、運用者設定、拒否規則、硬い失敗挙動、
D4 オフロードの帰結を率直に）、互換マトリクスに実装済み対
実機検証済みをセル毎に明記したハイブリッド列、Phase 6
ランブックに P6-22a–e（構築、a.2 証拠監査、HTB クラス
カウンタで証明する a.3 ライブシェーピング、a.4 撤回／
永続化／再起動、D9 受容枠を本人向けに残した a.5 対象
ハードウェア性能。VM 数値は a.5 を合格させません）を
追加しました。実装手順1–5はこれで完了です。文書のみで、
コードも挙動変更も無く、子項目合格は記録しません（a.2 の
証拠は完了するが合格記録は P6-22b 監査、a.3–a.5 は
Phase 6、ED-18b 処分は D8 により検証待ち）。件数は親21件の
ままです。


## Backend

| ID | 項目 | 現状と理由 | 解除条件 |
|---|---|---|---|
| BE-01 | captcha の実地検証 | Turnstile の実装（fail-closed）はあるが、実キーを設定した Backend 相手のログイン／登録の通し確認は未実施。ローカルは `CAPTCHA_ENFORCED=false` で運用していた | 実キー対を設定した Backend で1回通す サブ項目（パッチ83）：**BE-01a** 実キーでのログイン、**BE-01b** 実キーでの登録。従来の「1回通す」ではどちらか一方の合格で閉じられた。両フローとも別経路で captcha を検証するため両方必須。 |

## Frontend

| ID | 項目 | 現状と理由 | 解除条件 |
|---|---|---|---|
| FE-01 | モバイル対象 | Dioxus の初期対象は Web＋デスクトップのみ（2026-11-27 本人決定）。殻の分離だけ守っている | 本人がモバイルを再優先する サブ項目（パッチ83）：**FE-01a** iOS、**FE-01b** Android。一方の出荷は他方への縮小であってクローズではない。プラットフォームを外すのは主張縮小を伴う本人決定による N/A のみ。 |

## Agent

| ID | 項目 | 現状と理由 | 解除条件 |
|---|---|---|---|
| AG-09 | 実読み取り verb | パッチ38で実装済み：`get-device-os-routes`（`ip -json route`）、`get-device-logs`（ホワイトリスト済み filter の journal 読み、未対応 filter はエラー）、`get-bgp-status`（FRR 面は vtysh 通過）。`reset-lte`／`modify-lte-pin` は偽成功をやめエラー化（パッチ58以降、理由はカーネル委任の方針を明示）。パッチ95で残りも実装：VPP 面の `get-device-packet-traces` は原典手順（`clear trace`→`trace add <入力ノード> N`→有界待ち→`show trace max N`→`clear trace`、ヘッダ行除去）を vppctl で実行。入力ノードは接続方式毎（VPP+AF-XDP はピン留め VPP のプラグインに実在する `af_xdp-input`／`af-packet-input`、VPP+DPDK は原典の `dpdk-input`／`virtio-input`／`vmxnet3-input`）を順に試し、拒否されたノードは飛ばし、全滅は名指しエラー（偽の空リストにしない）。原典との意図的差異2点：`packets`（既定100・上限1000）と `timeout`（既定5秒・上限7秒）を backend のチャネル待ち10秒に収まるよう制限し、収集後に trace を clear して通常時はオフ（原典は張りっぱなし）。非 VPP 面は文書化された `[]` のまま。zebra-rs 面の `get-bgp-status` は `vtyctl vtysh -c "show bgp summary json"`（apply 経路が `show running-config` で既に使う読み取り表面）を読み、JSON オブジェクトが返らなければテキスト表を同じサマリー形状へ解析、失敗時は `{}`。zebra-rs 26.12.1 が JSON 形式に答えるかとテキスト表の正確な配置は実機確認点（P6-15e）。LTE/WiFi verb は AG-08 のカーネル委任により設計として確定（残件ではない） | 残るのは実機再テストのみ：各 VPP 接続方式でのトレース（P6-16a/b）と、セッション Established 状態での zebra-rs BGP 読み取り（P6-15e）。実装は原典形状とピン留め VPP プラグイン内容に基づきフェイク runner の単体テスト済みだが、実 VPP／実 zebra-rs では未実行。ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-15手順3とP6-16（パッチ95で表面採取から verb 再テストへ書き換え）。サブ項目（パッチ83）：**AG-09a.1** VPP+AF-XDP のトレース、**AG-09a.2** VPP+DPDK のトレース（ノード名・入力アークが接続方式で異なるため一方は他方を証明しない）、**AG-09b** zebra-rs の `get-bgp-status`。kernel/cradle のトレースは N/A（非 VPP 形態は文書化された `[]`）。FRR 形態は実装済み（パッチ38）。AG-09 は a.1・a.2・b 全ての実機再テスト合格でのみ閉じ、パッチ95の実装単独ではどれも合格しない。 第16弾（2026-12-20、単一VM netns範囲）でP6-16aはPARTIAL（実trace行返却・武装解除確認、無交通empty listとiperf交通traceは未証明）、第17弾（同日、同範囲）でもPARTIAL：静穏窓（対向FRR停止・DIA静的除去後）で`GET /traces`はHTTP 200、`traces:["No packets in trace buffer"]`を返却し、無交通応答を背景交通から初めて分離できたが空リスト`[]`そのものではなく、交通中は実trace行（`af_xdp-input`、ラボIF）を返却したものの11b不通でiperf自体は成立せず捕捉は制御・ping試行中心、終了後の武装解除は確認。AG-09a.1は合格しない。空トレースの空リスト化はパッチ153でコード修正済み。第18弾（2026-12-20夜、同範囲）でもP6-16aはPARTIAL：無交通の空リストそのものを初めて確認（静穏窓で`{"traces":[]}` HTTP 200を2回、パッチ153実機確認。本脚初回は背景IPv6マルチキャスト1件を捕捉し実trace行が返ったため無交通ではなかった）、ping交通では実trace行（Packet 1〜10、`af_xdp-input`、ラボIF）を返却し終了後の武装解除も確認（`show trace`はバッファ内パケットなし）、ただしiperf交通中（408〜529 Mbit/s）はverbが3回とも`traces:[]`を返却し手動vppctlでも同条件でiperfデータパケットは捕捉されず（BGP keepaliveのみ）verb側の整形・解析ではなくVPP側の捕捉挙動として新規欠陥候補F49に記録、機構未証明。転送パケットのtraceが先頭2ノード（`af_xdp-input`→`ip4-sv-reassembly-feature`）で終わる観測付きで、第18弾判定はPARTIAL。F49プローブ（2026-12-21、ピン留めVPP 27.02ローカル、VM未接触、本人決定はプローブ先行）：verb欠陥ではない。実機VPPはメインスレッドのみ（`vpp_workers`既定空、第18弾の`show trace`は全てthread 0ヘッダのみ）で、ローカルでワーカー付きでも`show trace`は全スレッドバッファを出しverbは全体を素通しするため、thread 0のみの読み漏らしはない。代替入力ノードpg-input（af_xdp-inputはCAP_NET_ADMIN/CAP_NET_RAW欠如でローカル不可）ではNAT44転送ストリームが128B／1514B、レート200000 ppsまで、arm数10/100/1000、ストリーム途中arm、verb同様の二重arm、確立済みNAT44セッションの全条件でarm数ちょうど捕捉し、レート・サイズ・数・順序・二重arm・セッション状態は捕捉を抑止せず、満杯バッファは空でなく満杯で返る。ethernet-input/ip4-inputへのarmは捕捉ゼロで、traceは入力ノードでのみ張れるためaf_xdp-inputが唯一のarm点で下流回避策はない。よってF49は高レート／フルサイズ転送交通におけるVPP AF-XDP入力の捕捉挙動（af_xdp-input内部の正確な機構とその経路でのレート対サイズ切り分けはローカル未証明。任意の次弾切り分け＝iperf中にarm 1000、小パケット高レート、フルサイズ低レート、は合格条件ではない）。本人決定2026-12-21：AG-09a.1受入条件をpingレート捕捉（交通中の実trace行、無交通空リスト、武装解除）に狭め、レート保証のない原典trace契約に合わせ、高レート捕捉は保証外と明記。狭めた条件は全て第18弾で確認済みのためAG-09a.1はその証拠で単一VM netns範囲で合格。AG-09はa.2（DPDK）とb（zebra-rs）で開いたまま。 |
| AG-11 | カーネル所有インタフェース向け NetworkManager チャネル | パッチ99（2026-12-13、本人の指示）で実装済み。範囲は原典モデルどおり：WiFi はアクセスポイント（`configuration.{"2.4GHz","5GHz"}`：`enable`、`ssid`、`password`、`operationMode`、`channel`、`securityMode` open/wpa-psk/wpa2-psk、`hideSsid`、`region`）、LTE はモデムベアラ（`configuration`：`enable`、`apn`、`auth`、`user`、`password`、`pin`。`add-lte`／`remove-lte` verb は同フィールド＋`metric`）。空でない configuration を持つカーネル所有インタフェースは NM bring-up 指定となり、変換層は型付き NM 接続を1件 plan に描画し（AP モードのバンド／チャネル／SSID／セキュリティ、GSM の APN／資格情報／PPP 認証 refuse スイッチ、アドレス付け込み：DHCP は `auto`、静的は `manual`、未アドレスのファミリは `disabled`）、そのデバイスへのホスト `ip` コマンドは出さない。configuration の無いインタフェースは AG-08 の素のホスト形式のままで `nmcli` を一切呼ばないため、NM が依存になるのは指定時だけ。APN 付き `add-lte` は同じ GSM 接続を upsert し、APN 無しは AG-08 の方針回答のまま。両バンド有効化、SSID/APN 無しの有効化、短い PSK、未知の security/auth は変換エラー。数えて注記する縮退：WiFi `region`（ホスト全体の規制ドメイン、接続毎ではない）と`operationMode`（バンドのみ）は適用しない。収束は既存コマンド runner 経由の `nmcli` サブプロセス（新規依存なし。D-Bus は依存コストで不採用）。実ターゲットは自前記録（`nm-connections.json`、0600、秘匿情報を含む）と照合して収束し、作成・変更再作成・撤回削除するのはagent 自身が作った `reflexion-<dev_id>-wifi|gsm` 接続のみ（down→delete、不在削除は成功）。同名の運用者接続は採用せず apply を拒否し、管理インタフェース（指定または検出、F5）束縛の接続はプログラム前に拒否。NM 不在は Ansible opt-in を名指しするエラーで、指定または記録がある場合のみ。秘匿プロパティ値は plan テキスト・`Debug`・注記・エラーのいずれにも出さない。Edge Ansible に opt-in `edge_networkmanager`（既定 off、`edge_docker`／`edge_strongswan` と同型）を追加：`network-manager` 導入、conf.d drop-in（`no-auto-default=*`、指定管理インタフェースは unmanaged）をユニット起動前に描画、teardown は導入時のみ drop-in とパッケージを除去。境界は不変：agent 自身のモデム固有ツール（ModemManager/QMI/AT）は導入しない（NM のモデム処理が許容されたカーネル委任） | 残るのは実 WiFi/LTE ハードウェアでの bring-up のみ。描画した AP/GSM プロパティ一式を対象ハードウェアで NM が受理するか、モデムが NM で駆動できる netdev を出すか、アソシエーション／ベアラ挙動は Phase 6 検証。証拠：`edge/agent/src/nm.rs`（収束＋fake-runner テスト）、`edge.rs` 変換 fixture、`sync.rs` 秘匿化／差分テスト、`realtarget.rs` ターゲットテスト、Ansible opt-in（YAML 検証済み、playbook 実走なし）。サブ項目（パッチ83）：**AG-11a** WiFi の NM bring-up（実装済み、実ハードウェアでの AP アソシエーションが残る）、**AG-11b** LTE（カーネルデバイスとしてのモデム）の NM bring-up（実装済み、実モデムでのベアラが残る）。一方の実装は他方を閉じず、どちらもコードだけでは閉じない。親は両方実機合格、または一方を本人決定で N/A（範囲外）と記録した時に閉じる。件数は親21件で不変。 |

## Edge・データプレーン

| ID | 項目 | 現状と理由 | 解除条件 |
|---|---|---|---|
| ED-02 | 実トラフィック／実 VM 検証（Phase 6） | 傘項目。(a) 転送・NAT・トンネルの通し、(b) multilink のカウンタ増減・品質再選択・キャリアダウン切替、(c) DPDK PMD バインド（vm-nic）、(d) FRR のライブ投入＋読み戻し、(e) `FRR_NAME_PREFIX` の実機照合、(f) zebra-rs の静的経路以外の読み戻し、(g) zebra-rs apt の通し、(h) Edge Ansible の通し（2026-12-05 に初回実行済みで 15/16 のバグを修正。残りはデータプレーン系）。サンドボックスでは tap 作成とパケット注入が塞がれていた | LAN 対向（第2 VM／ホスト）、PCI パススルー設定、Phase 6 の実行時間 ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-01〜P6-13（トポロジは第1節）。単一 VM netns 版（ランブック第12節、パッチ82）は、DPDK トラフィック脚と性能数値を除く全てについて第2 VM の要件を取り除く：クライアント／対向は既存 VM 内の namespace になり、劣化は `tc netem`。単一 VM 版実行の登録簿への効果は媒体が支える強さで記録する サブ項目（パッチ83）：話題別 ED-02a〜i（i は新規。applications 脚はランブックが ED-02 に割り当てていたが閉じる先のサブ項目が無かった）の下に、必須変種をドット付きで列挙。平面順序は **.1 kernel、.2 VPP+AF-XDP、.3 VPP+DPDK、.4 cradle**。ED-02 は必須ドット項目全件合格でのみ閉じる。カーネル合格は DPDK/VPP を、AF-XDP 合格（単一 VM 版 veth 上を含む）は DPDK を合格させない。単一 VM 版で合格できるのは .1/.2 のみ（媒体記録）。**ED-02a** 転送・NAT・firewall・IPv6・トンネル・LAN-NAT 1:1・QoS・IKEv2 の話題一式を各変種の形態で：a.1 kernel（nft、VXLAN と GRE+xfrm 両形式、tc HTB、strongSwan PSK＋証明書両形式）、a.2 VPP+AF-XDP、a.3 VPP+DPDK、a.4 cradle（ネイティブブリッジ＋開示付きカーネルハイブリッド。従来は任意スモークで何も閉じなかった）、a.5 両端管理（登録済み2エッジの鏡像適用。単一 VM 版では合格不可）。従来カバレッジマップは P6-03/04/05/12 のみで ED-02a を閉じ、LAN-NAT/QoS/IKEv2 脚と AF-XDP/cradle 脚を黙って欠いていた。**ED-02b** multilink：b.1 kernel 操舵（品質再選択・IPv6・ECMP 形式含む）、b.2 AF-XDP プラグイン（ML-01a 鏡像）、b.3 DPDK プラグイン（ML-01b 鏡像）、b.4 cradle 操舵（ED-08、パッチ98で zebra-rs 静的経路注入形式を実装。品質再選択・キャリア断・IPv6・ECMP・トンネルリンク出口の問題を含む必須脚。従来は操舵形態が無く N/A）。**ED-02c** DPDK バインド：c.1 VM（virtio）NIC＋再起動跨ぎ、c.2 物理 NIC（OP-08b 鏡像）。従来「実/VM NIC」ではどちらでも閉じられた。**ED-02d** FRR ライブ（ED-14 鏡像）：d.1 カーネル FIB、d.2 FRR+AF-XDP（linux-cp）、d.3 FRR+DPDK（linux-cp）、d.4 FRR+cradle は **N/A（cradle は zebra-rs 必須）**。**ED-02e** `FRR_NAME_PREFIX`（変種分割なし。zebra-rs は N/A）。**ED-02f** zebra-rs 読み戻し（ED-04 鏡像）：f.1 kernel、f.2 AF-XDP、f.3 DPDK、f.4 cradle。従来ランブックはデータプレーンを名指ししておらず単一組み合わせで閉じられた。**ED-02g** apt 通し：g.1 zebra-rs パッケージ、g.2 cradle-rs パッケージ（従来条件付きで飛ばせた）。**ED-02h** Edge Ansible 収束：h.1 FRR+DPDK 選択、h.2 kernel 選択、h.3 AF-XDP 選択、h.4 zebra-rs+cradle 選択（teardown は OP-04a/b）。**ED-02i** applications：i.1 Docker コンテナ形式、i.2 ntopng agent 半分（cli 注入）、i.3 ntopng 管理トリガー半分（fork backend にロジック無く blocked。i.2 合格は i.3 を合格させない）。Phase 6 第1弾（2026-12-13、単一 VM netns 版）は P6-01a/b/c、P6-02a、P6-03b/c、P6-04c、P6-05c/d を実行し合格子項目ゼロ。発見事項 F1（管理 apply がデータプレーン request を生成しない、登録インタフェースが placeholder、name-book 手動シード必須）はパッチ84でコード修正済み（fork ハンドラ順の backend request 生成＋明示失敗／件数注記、fork 準拠の登録正規化、接続時・apply 前の ライブインベントリマージ、gateway 含む agent フルインベントリ報告、カーネル系 name-book 自動シード。生成テスト・登録／マージ テスト・生成 set の agent 受理テストで検証）。これにより上記管理ワークフロー脚は再実行可能になる。F5（sync 撤回が冪等でなく、トンネル削除が失敗して管理既定経路へ解決する FRR 経路が残った）はパッチ85でコード修正済み（full-sync 置換が旧状態をルーティング優先で撤回、不在削除／既存作成の冪等化と失敗集約、部分失敗は failed 記録で再試行可能、接続サブネット内ゲートウェイの束縛、管理インタフェース解決の事前検査拒否、zebra-rs 空ドキュメント撤回。sync・変換・実ターゲットのテストと第1弾トンネル削除シナリオで検証）。F3/F4（カーネルプレーンが IPv4/IPv6 転送を有効化せず、`addr6` を落とし、一般 LAN NAT マスカレードを生成しなかった）はパッチ86でコード修正済み（plan が運ぶ転送 sysctl 意図＋実ターゲットの元の値の記録／復元、永続ベースラインは Edge Ansible 所有、`addr6` のホスト設定、NAT 有効な各 WAN へ束縛した LAN サブネットマスカレード（原典既定で有効、`wanNatEnabled` の opt-out とプールアドレスは backend が通す）、管理インタフェースへの NAT 拒否、開示付き nftables フォールバックでの cradle 描画 parity、VPP プレーンの一般 NAT44 feature＋インタフェースプールアドレス。変換・実ターゲット・backend 生成テストで検証）。F6（reflexion VPP プラグインがリリース tarball にも Edge Ansible 配備にも無く、agent が VPP apply のたびに LAN-NAT プラグイン状態を dump して DIA set が部分設定の後に途中失敗した）はパッチ87でコード修正済み（ピン留め VPP ツリーに対してビルドし、ビルドと各プラグイン sha256 を記録した manifest 付きでエッジ tarball へ。ツリー無しでは明示的宣言付き skip、CI でのビルドは OP-07f。Edge Ansible はインストール／再起動前に manifest をピンと照合し、チェックサム検証付きで VPP プラグインディレクトリへ入れ、起動時有効化、再起動後の `show plugins` 検証、teardown 除去。agent は設定が使う時だけプラグインに触れ、メッセージ表の事前検査で欠けた `.so` を名指しして綺麗に失敗。agent テスト、実ビルド含むパッケージング fixture、Ansible 構文／描画／manifest 拒否チェックで検証）。F2（DPDK の vfio-pci バインドが再起動を跨がなかった：モジュールロードと driver_override バインドが playbook 実行時だけの操作で、VPP がインタフェース無しで起動した）はパッチ88でコード修正済み（vfio-pci の modules-load.d、VPP の前に設定済みデバイスを収束的・冪等にバインドする reflexion-vfio-bind oneshot（管理インタフェースは指定またはデフォルト経路保持で拒否、欠落デバイスは名指し）、同ユニットを Require する vpp.service drop-in によりバインド失敗は VPP を名指しで失敗させる、デバイス無し vm-nic は事前拒否、teardown は永続化を除去してからカーネルドライバへ戻す。hugepages は sysctl.d で既に永続化済み。Ansible 構文／描画チェックと fake-sysfs スクリプトテスト（バインド、冪等な再実行、欠落／管理／デフォルト経路の拒否、収束除去）で検証）。F7（トンネル統計）はパッチ90（2026-12-13）でコード修正済みで、修正キューは完了。agent は実インタフェース（devId キー）／トンネル（番号キー）のカウンタデルタを報告する（VPP は `vppctl show interface`、カーネル系と kernel-owned デバイスは sysfs 統計、plan が各カウンタのデバイスを名指し、永続化した前回サンプルとのデルタ、トンネル status/rtt/drop は新しい品質測定から）。backend 変換はデルタをサンプル期間で割り（ワイヤ形状。従来は累積とみなして生エントリ同士を差分していた）、healing/wan_monitoring/health を保存エントリに保持し、healing とルータ状態をデバイスドキュメントへ、トンネル status をトンネルドキュメントへミラーし、組織サマリーは running デバイスを数え、アクティブトンネルを fork 方式で分類し、月次トラフィックを保存レートから積分する（いずれも従来 0／空固定）。フロントエンドは分類、healing 列、トンネルトラフィックチャートを表示。agent 統計／変換テスト、backend 変換・contract テスト、フロントエンドゲートで検証。ED-02 は全ドット子項目未合格で開いたまま。F1〜F7 の実機再検証（P6-02a 再起動脚と実カウンタ増減含む）は次トランシェ。F8（トンネル作成 API が無く、管理ワークフローではトンネルドキュメントを作れなかった）はパッチ91（2026-12-13）でコード修正済み（原典の apply 形式 `POST /api/devices/apply` の `tunnels` メソッド。サイト間 full-mesh／hub-and-spoke＋パスレーベル対応付け＋組織の暗号方式、peer は既定 IKEv2。syncgen が消費するドキュメントを作成し関係デバイスへ適用。`meta.encryptionMethod` と `routing: "static"` は plain-peer 脚向けの明記した拡張。フロントエンドに最小作成フォーム。contract テストで検証）。子項目合格なし、件数は親21件で不変。P6-05c/d のトンネル脚は管理ワークフローで表現可能になり、VM トランシェ待ち。F9（peer+PSK を syncgen が無条件拒否）はパッチ92（2026-12-13）でコード修正済み（原典は peer を IKEv2 でしか作らない。peer 形式でもデバイス形式の保存 `tunnelKeys` 形状を使い、無ければ apply 時に生成・永続化、導出 /31・SPI・aes-cbc-128/sha-256-128 は同一。plain peer への GRE+xfrm に deviceB 偽装は不要になった。パッチ91経由の deviceB 形式も可。導出値を assert する syncgen fixture で検証）。子項目合格なし。F11（name-book 自動シードがラボの手動シードを上書きしうる、veth 名は対象外）はパッチ93（2026-12-13）でコード修正済み（自動シードは不在レコードのみ、手動レコードは上書きしない。ラボ veth 名は文書化した `REFLEXION_INTERFACE_MAP` 環境変数で束縛し起動時に手動レコードとしてシード、管理インタフェース宛は拒否、不正値は起動時明示失敗。ユーザーガイド状態表に `name-book.json`、ランブック事前確認にマップを明記。agent テストで検証）。子項目合格なし。F10（デバイストークンローテーション経路が無く、露出トークンが有効なままだった）は本人の指示でパッチ94（2026-12-13）でコード修正済み（`POST /api/devices/{id}/rotate-token`、原典に形状が無い deliberate extra。確認まで重なる意味論：backend が pending トークン（jti 付きで実際に変わる）を生成し、認証済みデバイスチャネル経由でのみ配送（接続中は即時、オフラインは次回接続時）、agent がそれで再接続した時点で昇格して旧トークンが失効。配送確認後は旧トークン接続を拒否、再要求は同じ pending を再利用、配送済み未確認はオフライン中に再武装、配送失敗時は旧トークンが有効なまま。agent は新しい identity を原子的（0600、ステージ＋fsync＋rename）に永続化してから確認応答し、それで再接続。daemon は毎回 identity を読み直す。デバイスドキュメントは `deviceToken` を含まず、汎用更新で資格情報フィールドは設定できず、ローテーション応答はメタデータのみ。フロントエンドに確認付きローテーション操作、ユーザーガイド 5.6節とランブック証拠節に手順と重なりの代償（完了まで漏れた旧トークンは使用可能、即時遮断は承認取消／削除）を明記。backend contract テスト（オフライン pending、冪等性、認証、トークン非漏洩、PUT で資格情報設定不可）、agent ハンドラ／設定テスト、接続中・オフライン両ローテーションと旧トークン拒否の agent e2e で検証）。子項目合格なし、件数は親21件で不変。F8〜F11 はコード修正済み。第1弾で露出した VM トークンの実際のローテーションと第2弾脚は VM 待ち。Phase 6 第2弾（2026-12-14、単一 VM netns 版）は DPDK・kernel・AF-XDP 脚を、playbook が完了できない箇所では手動回避策付きで実行した：P6-01a（DPDK 収束）と P6-01c（AF-XDP 収束）は新規の Edge Ansible 欠陥2件で失敗——F12（プラグイン導入が manifest の `sha256:<64桁hex>` を `ansible.builtin.copy` の SHA1 専用 `checksum` に渡し、転送が無事でも常に失敗）と F13（`show plugins` 検証の `until` 式が出力の空行でクラッシュし番号付きエントリを誤読するため決して通らない）——一方 P6-01b（kernel 収束）、P6-03c/04c（kernel 転送・NAT・firewall と IPv6、F14 回避策を記録）、P6-02a のバインド＋永続化基準（リンク以外。ラボのキャリア制限）は第2弾記録で満たされた。F12/F13 はパッチ108でコード修正済み——sha256 はコピー後に `stat` の `checksum_algorithm` で検証し、プラグイン名は番号付き・番号なし両形式の `show plugins` 出力からシェルで抽出——検証は `scripts/test-vpp-plugin-ansible.sh`（`setup.yml` から実タスクを抽出し、stub プラグインと第2弾出力形状の stub `vppctl` に対して実行）。ここに子項目合格は記録せず ED-02 は開いたまま：P6-01a/01c 収束（2回目実行の冪等性含む）は第3弾で実機再検証し、残りの第2弾発見事項 F14〜F16 も併せて扱う。F14 はパッチ109でコード修正済み——ホストコマンドの冪等性分類は意図ゲート＋大文字小文字不区別（第2弾の小文字 `ipv6: address already assigned.`／`address not found.` 形状と v4／link／route／rule／xfrm／nft／tc の同族）、撤回失敗時は nft も tc も再構築せず、tc を nft より先に再構築し、nft 再構築失敗時は旧テーブルを復元——検証は agent テストの分類・適用→適用・撤回→撤回・失敗適用の状態整合 fixture まで。ここにも子項目合格は記録しない：手動 `addr6` 削除回避策なしのカーネル DIA／firewall 再適用脚（P6-03c/04c）、AF-XDP 脚へのプレーン切替撤回、最終クリーンアップ撤回は、F15/F16 と併せて第3弾で実機再検証する。F15 はパッチ110でコード修正済み——トンネルデバイス経路参照（`fwvx<N>`／`fwg<N>`、管理ワークフローが名指しする `ifname` 形）は未知の dev_id として拒否されず `finish` でそのトンネルのルーティングホストに解決し、物理 WAN へ明示束縛されたトンネル対向ゲートウェイは、接続サブネットに含むトンネルへ注記付きで再束縛する（第2弾の、決してインストールされなかった `ip route 192.168.60.0/24 10.100.0.5 p6-wan-a`）。未知の参照は拒否のままで、束縛は結果 set の外を決して名指ししないため F5 の管理経路安全性は保たれる——検証は agent テストの VXLAN／GRE 変換 fixture（明示参照と WAN 束縛形、FRR と zebra-rs）、未知インタフェース拒否、管理除外回帰まで。ここにも子項目合格は記録しない：手動投入でなく管理トンネル経路によるカーネル VXLAN（P6-05c）と GRE+xfrm（P6-05d）脚は、F16 と併せて第3弾で実機再検証する。F16 はパッチ111でコード修正済み——AF-XDP DIA 適用の名無し `retval -126` は、ピン留め VPP が NAT44-ED プラグインを無効状態でロードし agent が `nat44_ed_plugin_enable_disable` を送らなかったため、順序先頭の NAT44 呼び出し `nat44_interface_add_del_feature` が `VNET_API_ERROR_UNSUPPORTED` を返したもの。プロセスの最初の NAT44 操作が有効化し（1回のみ、有効化済み -170 許容、削除も同ゲート）、バイナリ API エラーは全てメッセージ名を名指しし、static-mapping タグはピン留め定義の固定 `string[64]` になった——検証は fake socksvr に対するエラー文脈・NAT44 順序テスト、vppgen fixture、抽出済みピン留め 27.02 ツリーへのバイナリ API プローブ（有効化前 feature/address -126、後 0、再有効化 -170、修正後 static mapping 0。VM はスリープ中のため実 VM 確認ではない）まで。ここにも子項目合格は記録しない：AF-XDP DIA 適用と P6-01c/03b/04b/05b 脚は第3弾で実機再検証する。F17（Phase 6 第3弾、2026-12-14：初回以降の全同期が `nat44_add_del_interface_addr` の retval -81 `VALUE_EXIST` で失敗し HTTP 502、経路がインストールされず P6-03b/04b/05b がブロック）はパッチ112でコード修正済み——agent が行う全バイナリ API 呼び出しを対象に、抽出済みピン留め VPP ツリーで追加／再追加／削除／再削除を実測した中央冪等分類（呼び出し＋意図＋retval）と、プローブで見つかった IKEv2／policer の `string[64]` 名・ACL リスト `n_input` の符号化修正——検証は表駆動の監査テスト、fake socksvr に対する NAT44 再適用テスト、ピン留めツリーへのプローブまで。ここに子項目合格は記録せず件数は親21件で不変：AF-XDP DIA 再適用と P6-03b/04b/05b 脚は第4弾で実機再検証する。F18（Phase 6 第3弾、2026-12-14：プレーン切替後も AF-XDP ホストインタフェースが link-DOWN のまま残り、XDP attach 済み・クライアント経路 linkdown・VPP TX syscall 失敗。手動 `ip link set up` で回復。ホスト netdev を up する仕組みが Ansible/agent のどちらにも無かった）はパッチ113でコード修正済み——ED-18a の af-packet WAN 準備に倣う両層方式で、`reflexion-af-xdp` oneshot が VPP 起動前（ブートと playbook 実行時）に `edge_af_xdp_interfaces` の netdev だけを up し（プレーン切替で収束除去、teardown で削除）、agent が同じ明示リスト（`REFLEXION_AF_XDP_INTERFACES`）から適用／フル同期のたびに link-up を再主張する。ED-18a の af-packet WAN netdev も同じ適用時再主張でカバー。管理インタフェース・`lo`・`tailscale0` は各層で名指し拒否、空の AF-XDP リストも拒否——検証は agent の選択／再主張／管理除外テストと `scripts/test-af-xdp-ansible.sh`（描画、stub `ip` 挙動、拒否 fixture）まで。ここに子項目合格は記録せず件数は親21件で不変：AF-XDP 脚（P6-01c/03b/04b/05b、手動介入なしのリンク状態）は第4弾で実機再検証する。F20（Phase 6 第4弾、2026-12-15：トンネル脚の適用が `create vxlan tunnel src 10.10.1.1 dst 10.10.1.2 src-port 4789 dst-port 4789 vni 1` への VPP CLI parse error で 502 になった。ピン留め VPP の構文はアンダースコアの `src_port`／`dst_port` で、ポート付き VXLAN トンネルは VPP データプレーンで決して作成できなかった。P6-05b）はパッチ114でコード修正済み——`add_vxlan` の描画と、ハイフン形を固定していた unit fixture がアンダースコア形になった。agent の他の全 VPP CLI 描画についても、ハイフン／アンダースコアの不一致をピン留めツリー（プラグイン／バイナリの help 文字列と、逐語 CLI 族——plan の `vpp_cli` 行、撤回合成、直接の `vppctl` 呼び出し、dump プローブ、trace ノード、カスタム fwabf CLI はツリー内プラグインに対して——へのローカルのピン留め VPP プローブ）に対して監査した。残るハイフン形トークン（`host-if`、`host-if-name`、`sa-in`／`sa-out`、`anti-replay-window`、`crypto-alg`／`crypto-key`、`show …` プローブ名、`quality-requirements`）はピン留め構文に一致し、アンダースコア形トークン（`override_default_route`、`select_group`、`af_xdp-input`）もそれぞれ一致する。他のハイフン／アンダースコア不一致は無かった——検証は修正した fixture とピン留めツリーへのプローブ（ハイフン形は parse error、アンダースコア形はトンネル作成成功）まで。ここに子項目合格は記録せず件数は親21件で不変：AF-XDP トンネル脚 P6-05b（ポート付き VXLAN 作成とトンネル経由疎通、再適用込み）は第5弾で実機再検証する。F21（Phase 6 第4弾、2026-12-15：linux-cp の tap vpp0/vpp1 にアドレスが無かった。`lcp-sync` が Ansible にも agent にもどこにも有効化されておらず、FRR は `192.168.60.0/24 via 10.10.1.2, vpp0 inactive` を示し、静的経路はカーネル／VPP FIB に決して届かず、AF-XDP 脚 P6-03b/04b は転送できなかった。診断用の手動 `vppctl lcp lcp-sync on` で tap にアドレスが付き、経路・ping v4/v6・NAT44 ICMP 書き換え・firewall deny が全て通ったが、これは回避策であり合格ではない。F16/F17 により第4弾まで隠れていた）はパッチ115でコード修正済み——F18 に倣う両層方式で、Ansible が3つの VPP プレーン全て（DPDK、AF-XDP、ED-18a ハイブリッド。`lcp create` ペアと tap 経由の FRR／zebra-rs ネクストホップ解決は3プレーン全てに存在するため AF-XDP 限定にはしない）の startup.conf に `linux-cp { lcp-sync }` を描画して VPP 起動のたびに効かせ、agent は VPP プレーンの適用／フル同期の先頭で、何かをプログラムする前に `lcp lcp-sync on` を再主張する。その設定なしに起動した VPP（古い startup.conf、手動起動、運用者の `lcp-sync off`）も次回同期で回復し、Ansible のみの修正が残す F19 と同型の穴は無い。手段の選択：ピン留め VPP 27.02 のバイナリ API には本体の同期スイッチのメッセージが無く（lcp.api.json にあるのは `lcp_sync_unnumbered_set` のみ）、再主張は CLI 経路で、agent 既存の `exec_vpp_cli` エラーマーカー処理を通す。有効化済みへの再有効化はピン留めプラグインの単なるセッターなので再主張は冪等かつ無条件で、インタフェース名を指定せずホスト netdev には触れない（管理インタフェースと `tailscale0` は無関係）。再主張が拒否されれば F21 と行を名指しして適用が失敗し、plan 状態は一切適用されない。kernel/cradle 計画はこのコマンドを発行しない。検証は agent テスト（VPP 3プレーンでの再主張、再適用と plan の `lcp create` より前の順序含む、kernel/cradle 除外、失敗時無適用）と Ansible 描画チェック（`scripts/test-af-xdp-ansible.sh` と `scripts/test-af-packet-wan-ansible.sh` が AF-XDP・DPDK・ハイブリッド各プレーンの startup.conf を描画し `lcp-sync` を要求）まで。ピン留めツリーへのプローブの限界も正直に記録する：抽出ツリーの linux_cp プラグインはこの VM ではロードできない（libnl 欠落）ため、startup.conf セクションと `on` 反復の冪等性はローカルで実測できなかった。セクション／キーワードはピン留め liblcp の設定関数に存在し、CLI 形式は第4弾で実機実証済みのものである。ここに子項目合格は記録せず件数は親21件で不変：AF-XDP 脚 P6-03b/04b（手動 lcp-sync 回避策なしの転送／NAT／firewall と IPv6、再適用込み）は第5弾で実機再検証する。F19（Phase 6 第4弾、2026-12-15：診断用の VPP 再起動後、全ての適用が `nat44_interface_add_del_feature` の retval -126 で 502 になった。NAT44 プラグイン有効化が agent プロセス毎に1回だけ（パッチ111）だったため、稼働中の agent の下での VPP 再起動——ED-13 watchdog のシナリオ——では agent も再起動するまで NAT44 が無効のまま残った。agent 再起動＋再適用で回復）はパッチ116でコード修正済み——有効化は削除を含め NAT44 の feature／interface-address／static-mapping 操作のたびに再主張される、F18/F21 の再主張パターンである。有効化済みへの再有効化は -170 `VNET_API_ERROR_FEATURE_ALREADY_ENABLED` を返し（抽出済みピン留め 27.02 ツリーで再びプローブ実測）、F17 の中央分類で既に成功として分類されているため再主張は無条件で、再起動した VPP は次の NAT44 操作で回復する。F19 は「1回だけ」クラスの3件目（F16 有効化未送信、F18 link-up、F21 lcp-sync）なので、VPP 再起動やホストリセットで黙って消える1回だけフラグと記録状態について agent 表面全体を監査した。小さく明らかに正しいため同パッチで修正：(1) ACL タグ→インデックス記録——再起動で無効化された記録インデックスの置換は -6 `NO_SUCH_ENTRY` を返し（プローブ実測）、agent 再起動まで全適用を失敗させ続けるところだった。ACL は新規作成し直して新しいインデックスを記録し、他の置換エラーは従来どおり伝播する。(2) アプリケーション識別の早期リターン——変化のない望ましい状態は VPP に触れず成功を返していたため、再起動で分類（テーブル、ポリサー、attach）が設定変更まで黙って未プログラムのまま残った。記録テーブルインデックスを `classify_table_ids`（応答形状をプローブ実測）に対して検証し、欠けたテーブルがあれば不在を許容する削除を持つ既存の全体再構築へ落ちる。監査済みでフル同期（watchdog 復元の形式）で既に再主張されるもの：QoS（不在マップへの egress-map 更新とマーキングは 0 を返す、プローブ実測。ポリサーと `policer_input` は再追加）、LAN NAT（プラグイン自身の dump から収束）、IKEv2/VRRP の plan 行、`vpp_cli` 行、nft/tc 再構築と転送 sysctl を含むホストコマンド、FRR 設定、読み戻し付き zebra-rs ドキュメント、ホストファイル（内容／モードをディスクと比較）、および VPP／ホスト起動のたびに効く Ansible 所有の起動状態（startup.conf のプラグイン有効化と `linux-cp { lcp-sync }`、sysctl.d ベースライン、vfio bind oneshot）。同種だが本パッチでは未修正で、専用パッチ向けに重大度付きで列挙：(a) 高——multilink 収束は永続化された記録状態（リンク、ポリシー、attachment、ラベルレジストリ、ポリシー ID、ACL インデックス）との差分で決まるため、VPP 再起動で fwabf プラグインが空になっても収束は成功を報告する。dump がカバーするのはポリシー／ラベルのみで、記録のリセットはラベルとポリシー ID の割り当てに干渉するため、専用設計（dump 検証付き再プログラム、または transport 横断の接続世代無効化）が要る。(b) 中低——delta 適用は delta のホスト行だけを再実行する（nft/tc 再構築と sysctl 再主張は触れた時のみ）ため、外部のホスト状態リセットは次の delta でなく次のフル同期で回復する。(c) 低——NetworkManager 収束は記録が望ましい状態に一致する接続をスキップする（NM 自身が接続を永続化するため、外部削除か NM 状態消去でのみ効く）。swanctl 設定はファイル内容が動いた時だけ charon へロードされる（charon 単独の再起動は次の設定変更まで回復しない）。検証は NAT44 再主張・陳腐化 ACL インデックス・appid 再構築について再起動を模した fake socksvr テストと、ピン留めツリーへのプローブ（有効化／再有効化 0/-170、陳腐化 ACL 置換 -6、不在 QoS マップ更新とマーキング 0、`classify_table_ids` の空／有り）まで。ここに子項目合格は記録せず件数は親21件で不変：ライブ確認（稼働中 agent の下での VPP 再起動後、agent 再起動なしの適用、再適用込み）は第5弾で実機再検証する。F22（Phase 6 第4弾、2026-12-15：AF-XDP プレーンの NAT44 経由 TCP が接続できなかった——iperf3 v4/v6 タイムアウト、client2 で捕捉した SYN は `cksum 0xd73b (incorrect -> 0xfde6)`、SYN-ACK 無し、VPP は `ip4-local bad udp checksum` を計数。一方 ICMP／NAT-ICMP／firewall deny は F21 回避策の下で通った）は**製品欠陥ではなくラボ起因**と切り分け、パッチ117でラボ側を修正した。証拠の連鎖：捕捉したチェックサムフィールドは、TCP タイムスタンプ（したがって正しいチェックサム）が変わる再送を跨いで 0xd73b に凍結しており、0xd73b はちょうど NAT44 の増分チェックサム更新（送信元 192.168.50.10→10.10.1.1、ポート不変）を 0xef93——疑似ヘッダの和だけ、すなわち `CHECKSUM_PARTIAL` フィールド——に適用した値である。namespace のカーネルは tx チェックサムオフロードが広告された veth へ SYN を出し、完成を受信側に委ねた。AF-XDP プログラムはホストスタックが完成させる前にフレームを取り、VPP NAT44 は部分フィールドを完全なチェックサムとして更新した。ICMP には疑似ヘッダが無くソフトウェアでチェックサムされ、UDP と IPv6 TCP は同じ部分フィールドを持つ（bad UDP カウンタと、NAT 無関係の iperf3 -6 失敗の理由）。カーネル脚 P6-03c で同じ NAT44 TCP が通ったのは、ホストスタックが部分チェックサムのメタデータを理解するためである。実 NIC では送信側がワイヤ上でチェックサムを完成させてから AF-XDP がフレームを受け取るので、agent/VPP の変更は不要である。パッチ117は `scripts/phase6-netns.sh setup` が全てのラボ veth 端（ホスト側・namespace 側、実行毎に再主張、できなければ明示的失敗）で tx チェックサム／TSO／GSO／GRO を無効化し、機構と脚前確認をランブック12.3節（日英）に記し、stub テスト（`scripts/test-phase6-netns.sh`）を追加した。ethtool の形式は実 veth でローカル確認済み。ここに子項目合格は記録せず件数は親21件で不変：P6-03b/04b（iperf3 v4/v6 完走、client2 で SYN チェックサム検証、再適用込み）は第5弾で実機再検証する。F23候補（Phase 6 第4弾、2026-12-15、第4弾記録では番号なし。パッチ117で評価）：VPP の AF_XDP ソケットが第3弾撤去で削除されたラボ veth インスタンスに束縛されたまま、データプレーンが死んでいるのに適用が成功を返し続けた（現在の veth に XDP プログラム無し、ARP FAILED、rx カウンタ静止）。`changed=0` の Ansible 再実行は VPP を再起動せず回復しない。評価：これは F23 に値する——死んだデータプレーンへの黙った適用成功は F18 の形であり、本番の類似事象（稼働中 VPP の下での netdev 再作成）は実在する——が、修正は未実装の判断事項である：(a) agent が適用時に、列挙 AF_XDP netdev 毎に XDP プログラムの有無を確認し、無ければ名指しで適用を失敗させる（先に VM で `ip -details link`／netlink 形式のプローブ実測が必要。検知のみで回復しない）。(b) 陳腐化検知時に AF_XDP インタフェース再作成または VPP 再起動で回復する（回復するが、適用内の VPP 再起動は大きな意味論的ステップ）。(c) ラボ手順のみ（ラボ再作成後の VPP 再起動——パッチ117でランブック12.3節の順序規則とし、脚前の `bpftool net list` 確認付き）。決まるまでは (c) が防御であり、合格は記録せず件数は親21件で不変。F20フォローアップ（引数形状監査、2026-12-15、パッチ118）：F20監査（パッチ114）はハイフン／アンダースコアのトークン綴りのみが対象だった。ピン留め VPP 27.02 へのプローブ——ローカル1インスタンス、agent と同じくコマンド毎に個別の `vppctl` 起動、`vppctl` はエラーでも終了コード0のため stdout のテキストで判定——で、そのトークンの背後の引数形状が族全体で誤っていたことが分かり、F20の「他の不一致は無し」という文は引数形状・動詞順序・名前の文字集合については置き換えられる。実測：名前のみのトンネル削除は無い（`delete vxlan tunnel <name>`／`delete gre tunnel <name>` は unknown input）。削除は作成形式に `del` を付け同一性パラメータを繰り返す形——VXLAN は src／dst／vni に描画時の `src_port`（`src_port` は同一性、`dst_port` と instance は同一性でない。再削除は `tunnel does not exist...`）、GRE は src／dst／`teb`（`teb` は同一性。再削除は `GRE tunnel doesn't exist`）。ループバック削除には `intfc` キーワードが要る（`delete loopback interface intfc loop<N>`。不在時は `unknown interface 'loop<N>'`）。IPsec 保護は動詞がインタフェースの前に来る（`ipsec tunnel protect add <gre> sa-in .. sa-out ..`、再追加は冪等。解除は引数なしの `protect del <gre>` で SA 引数は parse error、不在の保護解除は `failed: -6`）。SA の完全性トークンは `integr-*` でなく `integ-alg`／`integ-key`（再追加 `failed: -116`、再削除 `failed: -6`。backend のフィールド名は `integr-*` のまま）。anti-replay 行の動詞順序は `ikev2 profile set <name> anti-replay-window 512` で、CLI のプロファイル名は英数字と `_` のみ——バイナリ API は `tunnel-<id>` を受け付けるが CLI 行では名指しできない——ため VPP プロファイルは API の add／set／del と CLI 行を通して `tunnel_<id>` へ改名し、カーネルの strongSwan 接続名はハイフンのまま（制約は VPP CLI 限定。改名はアップグレード時に charon のロード済み接続を孤児にするだけで利得が無い）。dump プローブ `show fib entries` は unknown input で、正しくは `show fib entry`（隣の `show fib paths`／`path-lists` 形式は未プローブで描画のまま、未検証）。パッチ118は描画（同一集合内の削除はトンネル記録に同一性パラメータを保持——新しい永続ストアは無し——パラメータ削除を描画し、VXLAN 削除では `dst_port` を省略し、SA／GRE 削除の前に保護を解除）と撤回合成（置き換えられた作成行を両ポート綴りで解析するため F20 以前の plan も撤回できる。正規化パラメータ同一のガードで綴りアップグレード時のトンネルを生かし、`dst_port` のみの変更は削除＋再作成する。存続する GRE が保護を失う場合は `protect del` を合成し、置き換えられた plan の両 protect 綴りを受け付ける。anti-replay の両綴りは撤回時 no-op）を修正し、プローブ実測の冪等マーカー（`doesn't exist`、撤回時の SA／protect の `failed: -6`、適用時の SA 再追加 `failed: -116`）を意図ゲート付きで追加した。未プローブ：up 状態・ブリッジ参加中のトンネル／ループバック削除（agent は先に state down する）、保護中の SA 削除（同一集合内経路は先に保護解除する。撤回経路は GRE 削除が保護を持ち去る形のまま）、IPv6 トンネル端点。検証はピン留め VPP プローブと agent unit テスト（描画 fixture、旧綴り含む撤回合成、同一パラメータ・ガード、protect 合成、マーカー分類）まで。ここに子項目合格は記録せず件数は親21件で不変：ライブ確認（AF-XDP 脚でのトンネル作成／削除／再適用と IKEv2 プロファイル＋anti-replay）は第5弾で実機再検証する。F24（Phase 6 第5弾、2026-12-15：P6-03b/04b は合格——F19/F20/F21/F22 とパッチ118 は全て実機確認——だが P6-05b は不合格。ポート付き VXLAN トンネルは作成され ARP もカプセル化され対向応答も戻るのに `vxlan_tunnel0` の rx が0のままで隣接解決せず、inbound トンネルパケットで `nat44-ed-out2in-slowpath no translation` が増えた）はパッチ119でコード修正済み。抽出済みピン留め VPP 27.02 での切り分け（NAT44 out の WAN とそのアドレスに終端する VXLAN トンネルへ packet-generator 注入）で機構を証明した：out2in feature が inbound トンネル終端 UDP を VXLAN decap の前に落とし、ローカル VXLAN ポートへの NAT44 identity mapping で decap できる（トンネル経由 ICMP 応答。再追加 -81 `VALUE_EXIST`、再削除 -6 `NO_SUCH_ENTRY`、両方分類済み）。同じプローブで、identity mapping 無しの IKE UDP 500 も同様に落ち、GRE/ESP の identity mapping（プロトコル47/50、ポート0）は受理されトラフィックが `gre4-input` へ通ることも分かった——が、VPP のどのトンネルモードも GRE/ESP/IKE を WAN に露出しない（全て VXLAN underlay 上。PSK/IKEv2 の GRE+IPsec はその内側）ため、修正は VXLAN 終端のみを mapping する：組織 VXLAN ポートと各トンネルの実効ローカルポート（`dstPort`、無ければ組織ポート、無ければ4789）を、NAT44 out feature を持つ全 WAN（一般 WAN NAT または firewall port-forward/1:1 経路）へ。原典 agent の `add-vxlan-config` が全 WAN へ張る identity mapping を踏襲し、トンネル毎ポートへ拡張した形である。`nat44 forwarding enable` は不採用：原典は forwarding を明示的に無効化しており、有効化はトンネル終端だけでなく未変換 inbound トラフィック全てを通してしまう。カーネルプレーンは不要（masquerade は postrouting のみでローカル配送は横取りされない——P6-05c/d が合格した理由）。検証はピン留め VPP プローブと agent unit テスト（組織／トンネル毎ポートと NAT 無し除外を含む変換 fixture、body fixture、分類監査）まで。ここに子項目合格は記録せず件数は親21件で不変：P6-05b（トンネル疎通＋削除・再apply）は第6弾で実機再検証する。F25（Phase 6 第6弾、2026-12-16：P6-05b は PARTIAL——F24 修正は実機確認（identity mapping 有り、隣接解決、トンネル ping／iperf3 MSS 1200／削除・再作成・繰り返し apply 全て合格）だが順方向デフォルト MSS TCP がブラックホールし、DF ping -s 1472 は100%ロス、-s 1400 は通過）はパッチ120でコード修正済み。根本原因2件とも抽出済みピン留め VPP 27.02 でプローブ実測：(1) agent は backend が計算する `tcp-mss-clamp` を描画していなかった（注記は「plan の外で適用」と主張していた。原典 agent はルーティング loopback へ `set interface tcp-mss-clamp loop<N> ip4 tx ip4-mss <m> ip6 tx ip6-mss <m>` を描画する。設定／反復／無効化と `show interface tcp-mss-clamp` は全て受理）。(2) loopback MTU 行は物理形式 `set interface mtu <n> loop<N>` で Unsupported として拒否されていた（終了コード0、エラーマーカー無し、無言で無視）。loop0／vxlan_tunnel0 は MTU 9000 のまま、クランプも PTB も無かった。プロトコル形式 `set interface mtu packet <n> loop<N>` が L3 MTU を設定する。backend はクランプ導出で非暗号トンネルへ実際の VXLAN オーバーヘッド50バイト（外側 Ethernet 14＋IP 20＋UDP 8＋VXLAN 8）を計上するようになった。原典の0からの意図的逸脱である：MTU 1500 の WAN でクランプは1410（従来1460はオーバーヘッド込みで WAN MTU を超えた）。暗号化は150のまま（VXLAN+GRE+ESP）。ジャンボ WAN は不変。カーネル系プレーンはクランプ規則を描画しない（トンネルデバイス MTU＋カーネル PMTU。P6-05c/d が合格した理由）旨を注記に明記した。クランプ行の撤回は no-op（loopback と共に消える）。検証はピン留め VPP プローブと agent／backend unit テスト（クランプ＋packet MTU 描画 fixture、tunnel_mtu オーバーヘッド各ケース）まで。ここに子項目合格は記録せず件数は親21件で不変：P6-05b（順方向デフォルト MSS iperf3 完走、DF 大 ping の PTB または通過、削除・再apply）は第7弾で実機再検証する。 **第1〜第7弾反映（パッチ121、2026-12-16）**：媒体は単一 VM netns 版（本人の VirtualBox VM、Ubuntu 26.04、virtio 管理 NIC＋veth ラボインタフェース、FRR 制御プレーン、管理ワークフロー通し）。最終判定（回避策付き合格は後のクリーン合格を引用）：P6-01a/b/c 収束 PASS（第3弾、2回目 changed=0）で ED-02h.1/h.2/h.3 合格、h.4 未実施。P6-02a は PARTIAL（第2弾：vfio バインドと再起動永続化は実証、リンク基準はラボキャリアで未達）で ED-02c.1 は合格せず、c.2 未実施。カーネル P6-03c/04c/05c/05d PASS（第3弾）、AF-XDP P6-03b/04b PASS（第5弾）、P6-05b PASS（第7弾）。ただし ED-02a.1/a.2 は LAN-NAT 1:1・QoS・IKEv2 脚が未実施のため合格せず、a.3 DPDK トラフィック脚は多 VM／実機要で未実施、a.4 cradle・a.5 両端管理・multilink・zebra-rs・applications 脚も未実施。FRR は管理静的経路のインストール（カーネル FIB と linux-cp 経由 VPP FIB）を観測したが P6-11 話題一式は未実施で ED-02d/ED-14 は合格せず。欠陥 F1〜F21・F24・F25 はコード修正済み（パッチ84〜120）で各脚の再実行により実機確認済み（F2 はリンク基準除く、F10 は第2弾で実ローテーション実施）。F22 はラボ起因（veth チェックサムオフロード）で製品欠陥ではなく、ラボ修正を第5弾で確認。F23（死んだデータプレーンで apply 成功）と multilink 収束の VPP 再起動後問題は判断待ちのまま開いており、本反映では閉じない。親項目は1件も閉じず、件数は親21件で不変。 F31（第8弾、2026-12-16：P6-07c FAIL。既定 noqueue qdisc のみのインタフェースへの初回カーネル QoS 適用が、tc teardown の root 削除への `Cannot delete qdisc with handle of zero` を F14 意図ゲート分類が知らず 502）はパッチ122でコード修正済み——同形状を削除意図の成功として分類。tc teardown 監査では他に無防備な表面なし（ingress 不在は分類済み、tc class/filter 削除は存在せず、シェル teardown は既に `|| true`）。ここに子項目合格は記録せず件数は親21件で不変：P6-07c は第9弾で実機再検証する。 F28（第8弾、2026-12-16：P6-07b FAIL。AF-XDP QoS 適用が appid マーカーポリサー作成の `policer_add_del` -7 で決定的に 502）はパッチ123でコード修正済み——ピン留め VPP 27.02 へのバイナリ API プローブで、疑われたレート／バースト上限は検証範囲に存在せず（cir 100,000,000 kbps、cb 125,000,000 とも受理）、VPP はポリサー型毎に形状を検証することが分かった：1R2C は eir = eb = 0 必須、2R3C は全レート非ゼロかつ eir >= cir 必須、cir/cb ゼロも -7。マーカーと threshold ポリサー（1R2C、従来 eb = cb）は eir/eb をゼロのままにしレートとアクションは不変。インタフェースポリサーは cir >= 1、分類ポリサーはゼロ／逆転パーセントを eir >= cir >= 1 へクランプ。ここに子項目合格は記録せず件数は親21件で不変：P6-07b は第9弾で実機再検証する。 F27（第8弾、2026-12-16：P6-06b FAIL。LAN-NAT のマッピング prefix 経路が VPP FIB にも FRR にも無く、plan の注記は applier が静的経路として広告すると主張していたが実装が無かったため、戻り／内向きトラフィックが届かなかった。手動の経路＋静的 loopback neighbor で ping／iperf3 双方向は通った（456/499 Mbit/s）が回避策であり合格ではない）はパッチ124でコード修正済み——原典 agent の広告を描画する：マッピング prefix 毎の VPP receive 経路（`ip route add <prefix> via rx-ip4 <loopback>`、原典の INTERFACE_RX 経路の CLI 形式。ピン留め VPP 27.02 でプローブ実測済みで、neighbor 無しの内向き変換と追加／削除反復の冪等性を含む）、FRR の Null0 静的経路と再配布 ACL／route-map および OSPF のその経由の再配布、綺麗な撤回（FRR 否定、経路は loopback より先に削除）、対向広告の形式が無い zebra-rs では注記。lannat プラグインはインタフェース毎に feature 有効化を追跡し、再 attach で arc が重複せず、空の match list では detach される。ここに子項目合格は記録せず件数は親21件で不変：P6-06b は第9弾で実機再検証し、ED-02a.2 の LAN-NAT 脚は未合格のまま。 F26（P6-06 プローブで見つかった lannat 再 attach の arc 重複）はパッチ125でクローズ——インタフェース毎の feature 追跡自体はパッチ124で実装済みで、本パッチは両ピン留めツリー（26.06 `26.06.0-36~ga342aed52` と 27.02 `27.02-rc0~975-g84d995637`。クリーンビルド、ロード、再 attach 3回で arc エントリがインタフェース毎に1つ、空 attach で無効化、単一 detach で消去、再 detach は無言成功）でプローブ検証し、agent 側を監査（LAN-NAT 状態のキャッシュ無し。収束はプラグイン dump との差分なのでVPP 再起動は新規 set＋attach となり重複しない。unit テストで固定）し、multilinkプラグインの同型欠陥（遷移追跡はあるが状態記録が feature 切替より先で、切替失敗が再試行で回復不能）を切替先行に修正した。ここに子項目合格は記録せず件数は親21件で不変：LAN-NAT 脚は P6-06b と共に第9弾で実機再検証する。 F30（第8弾、2026-12-16：P6-06c はカーネル形式でのみ PASS。同一保存 LAN-NAT ルールで両プレーンを賄えず、カーネル描画は SNAT を `source.interface` の postrouting `oifname` に束縛したため正規（原典）形式は出口に一致せず内向き開始が死に、カーネル形式の逆向き destination 対は VPP の戻り match を固定した）はパッチ126でコード修正済み——保存形式を原典形式（LAN 入口インタフェースを持つ source 対、destination 対は順方向 DNAT のみで任意、戻り変換は全プレーンで導出）に統一し、カーネル／cradle の nftables 描画はそこから SNAT と内向き DNAT を導出、VPP 描画とパッチ124の広告は不変、保存済みカーネル回避策ルールは agent が読み取り時に移行（入口は単一 LAN インタフェースから推定、移行は注記）、syncgen は destination 半分を必須としない。ここに子項目合格は記録せず件数は親21件で不変：P6-06b/c は同一保存ルールを両プレーンで使う形で第9弾で実機再検証し、ED-02a.1/a.2 の LAN-NAT 脚は未合格のまま。 F29（第8弾、2026-12-16：AF-XDP から kernel への切替で最初の kernel apply が 502 で詰まった。Ansible が既に VPP を停止していた（ED-09b の停止先行順序）のに置き換えられた AF-XDP plan の撤回が VPP API／CLI を呼び（接続拒否）、手動再起動した VPP には旧インタフェースが無く（`lcp delete` unknown input。その起動では linux-cp 未ロードで、`lcp delete <if-name>` 形式自体はピン留めプラグインどおり正しい）、name-book の VPP 名がカーネル netdev として解決した。復旧は applied 状態と name-book の手作業だった）はパッチ127でコード修正済み——撤回は全方向で不在の旧プレーンを許容する：VPP を使わない結果 plan は VPP 経由で撤回せず名指し skip、制御プレーン切替は停止したデーモンの撤回を両方向で skip（永続ファイルは再選択時に再収束）、VPP plan での VPP 不在撤回は名指し skip で適用側は明示失敗のまま、消えたインタフェースのオブジェクトは不在分類（消えた loopback への rx-ip4 受信経路削除がピン留め VPP で parse error になる件もプローブ実測で含む。linux-cp ロード時の不在形式は libnl 欠落でローカル未プローブ）、kernel を離れる際は multilink 操舵帯を撤回、name-book レコードは新プレーンの証拠で検証する。ここに子項目合格は記録せず件数は親21件で不変：cleanup なしの AF-XDP⇔kernel 往復は第9弾で実機再検証する。 **第8弾反映（パッチ128、2026-12-17）**：媒体は同じ単一 VM netns 版（本人の VirtualBox VM、Ubuntu 26.04、virtio/veth、FRR 制御プレーン、管理ワークフロー通し）。判定は記録どおり：P6-06c kernel LAN-NAT 1:1 はカーネル形式で PASS（双方向 ping／iperf3、繰り返し apply 冪等、撤回綺麗）で F30 を記録——同一保存ルールで両プレーンを賄えず、パッチ126で保存形式を統一したため、この合格は黙って持ち越さず P6-06c は統一形式で第9弾で再検証する。P6-06b AF-XDP LAN-NAT 1:1 は FAIL F27（プラグイン変換自体はワイヤ上と手動経路＋neighbor 回避策で証明済み、456/499 Mbit/s、だが製品がマッピング prefix の経路／neighbor を入れず戻り／内向きが届かなかった。回避策は合格ではない）。P6-07b AF-XDP QoS は FAIL F28（マーカー policer 作成が拒否され apply が決定的に502）。P6-07c kernel QoS tc HTB は FAIL F31（既定 noqueue インタフェースへの初回 apply で tc teardown が不在許容でなく502）。F29：cleanup なしの AF-XDP→kernel プレーン切替で apply が手動の状態手術まで詰まった。F26（lannat 再 attach の arc 重複、事前プローブで発見）は第8弾では観測されなかった（繰り返し apply でも feature は1件）——再 attach 経路を踏んでいないため解消確認ではない。F26〜F31 の修正はパッチ122〜127でコード修正済み（プローブ／unit 検証は各記録どおり）で、実機再検証は第9弾待ち。本反映では新規合格を記録しない。ED-02a.1/a.2 は部分合格のまま、親項目は1件も閉じず、件数は親21件で不変。 F32（第9弾、2026-12-18：`pci:` 接頭辞なしの interface-map キーが無言で無効だった——そのまま保存され `pci:...` 照会に一致せず、それまで隠していた既存 `pci:` レコードを F29 の残留除去が落として露見。最初の DIA apply は `lcp create pci-0000-00-08-00 host-if vpp0` unknown input で HTTP 502）はパッチ129（2026-12-18）でコード修正済み——キーは解析時に照会形式へ正規化（裸の PCI に `pci:` 接頭辞、hex 小文字化、1桁 function ゼロ埋め、VLAN の PCI 末尾と裸の USB パスも同様、警告ログ付きで既存の手書き map はそのまま動く）、照会形式を持たないキー・空白を含む名前・正規化後の重複は起動時に明示的失敗、シード側も同じ正規化と拒否、管理インタフェース宛拒否は不変。同族の無言無効綴り（ゼロ埋めなし／大文字 PCI、裸の VLAN 末尾、裸の USB パス）も一貫して扱う。検証は agent unit テストまでで、実機再検証は第10弾。子項目合格は記録せず、件数は親21件で不変。 F33（第9弾、2026-12-18：パッチ124の LAN NAT 広告の撤回が文脈なしの `no match ip address flexiwan-redist-lan-nat-acl` と `no redistribute static route-map flexiwan-redist-lan-nat-rm` でステージ済み設定の検証に失敗し、以降の apply が手動 vtysh 除去＋agent 再起動まで全て 502 で詰まった）の撤回詰まり部分はパッチ130（2026-12-18）でコード修正済み——`frr_config` 差分はエントリを囲むヘッダで鍵付けし変更されたブロック子行は両側で文脈を伴い（address-family 孫行含む）、撤回はブロック全体を検証付き単一 vtysh 起動として描画の逆順で否定し（同族全てで参照が被参照より先：再配布／route-map match／access-list、prefix-list、address-family／neighbor、router／interface）、落とされる route-map ブロックは空の permit エントリを残さず全体削除され、撤回時の不在応答は名指し skip（F29 の規律）で決して詰まらない。検証は第9弾の正確な行を使った文脈忠実な vtysh fake に対する agent unit テストまでで、実機再検証は第10弾。F33 (a)（Null0 静的経路が linux-cp 経由で rx 経路を上書きする FIB drop として同期される件）と (b)（identity mapping 無しの NAT44 out2in が内向き開始を落とす件）は本パッチでは修正しておらず、広告方式は専用の設計段階向けに開いたままで P6-06b は FAIL のまま。子項目合格は記録せず、件数は親21件で不変。 F35（第9弾、2026-12-18：P6-07c カーネル QoS tc HTB は起動し EF マーキングもワイヤに出たが、IP ヘッダチェックサムが壊れて分類された TCP がブラックホールし、qos-off で回復）はパッチ131（2026-12-18）でコード修正済み。第9弾証拠からの切り分け：両キューの設置済み pedit キーは `val 00020000 mask fffcffff`、キャプチャは tos 0xb8 -> 0xba、bad cksum 0x4e83 -> 0x4e81 で、誤差は TOS の +2 差分と正確に一致し疑似ヘッダ成分は無いため、veth オフロードやキャプチャの人工物ではなく製品欠陥。描画されていた `pedit ex munge ip dsfield set <codepoint> retain 0x3` は tc-pedit(8) の読み違いで、`retain` は set 値が書く dsfield ビットを名指しするためECN ビットだけが書き換わり（EF 46 も AF11 10 も `codepoint & 0x3` = 2）、チェックサム再計算も無かった。フィルタは `set <codepoint << 2> retain 0xfc pipe action csum ip4h`（tc-pedit(8) の DSCP 形式、ECN 保持、ヘッダチェックサム再計算）を描画するようになった。検証は agent 描画テスト（tc 行 golden と、一致する全 dsfield 値での pedit シミュレーション）までで、ローカルカーネルに sch_htb/cls_u32/sch_ingress が無くnetns 再現はここではできなかったため、実機再検証は第10弾。P6-07c はそれまで FAIL のまま。子項目合格は記録せず、件数は親21件で不変。 F34（第9弾：P6-07b AF-XDP QoS は apply 200 で policer/classify も作られ feature も両 arc に付いたが、classify hits 0 で DSCP マーキングも inbound policing も効かなかった）はパッチ132（2026-12-18）でコード修正済み。抽出したピン留め VPP 27.02 へ packet-generator で注入して実測：agent のテーブルそのまま（skip 0、IPv4 ヘッダ先頭起点の mask レイアウト）では双方向とも転送されるが hits 0・DSCP 0 で、IPv4 ヘッダ起点に直したオフセットでも一致しなかった。classify ウィンドウの起点はパケット先頭で、`current_data_flag`／`current_data_offset` は policer-classify ノードではウィンドウを動かさない。正規の `l3 ip4` 形式（1 vector skip、ウィンドウ内オフセットはプロトコル7・送信元アドレス10・宛先アドレス14・ポート18/20、session match は skip した vector を含む48バイトで32バイトは -7 拒否）では双方向とも 10/10 hits し EF マーキングが出て、出口の `ip4-qos-mark` は policer の DSCP を上書きしなかった（この構成に `qos_record` は無い）。VLAN タグ付き attach インタフェースではウィンドウが4バイトずれて一致しない。テーブルは scope 毎に共有されるため、タグ付きインタフェースは既知の制限として残る。検証はピン留めプローブと agent の符号化／レイアウトテストまでで、実機再検証は第10弾。P6-07b はそれまで FAIL のまま。子項目合格は記録せず、件数は親21件で不変。 F33 (a)(b)（第9弾：P6-06b AF-XDP LAN-NAT は、パッチ124の広告の FRR Null0 静的経路が linux-cp 経由で VPP FIB へ drop 経路として同期され loopback 受信経路を上書きして双方向100%ロスし、ブラックホールを手動で外しても identity mapping 無しの NAT44 out2in が内向き開始を `no translation` で落とした）はパッチ133（2026-12-18）でコード修正済みで、F32〜F35 キューは完了。原典が Null0 を使えたのは linux-cp が無かったためで、1:1 アクションも NAT44 自身のものだった。静的経路は専用のホスト dummy デバイス（`fw-lannat0`、linux-cp ペア無し、ホストコマンドで FRR セクションより前に作成し否定の後に撤回）を指すようになり、prefix は既存 ACL/route-map 再配布のために FRR RIB に残りつつ受信経路が唯一の FIB 経路のままになる。WAN が out feature を持つ場合はマッピングアドレス毎に address-only の NAT44 identity mapping（flags 8、全プロトコル／ポート）を張り、内向き開始が out2in を通る（reflexion のプラグインは NAT44 と別なので identity mapping が橋。/24 より広いマッピング prefix は名指しで拒否）。検証は抽出済みピン留め VPP 27.02 への複合プローブ（プラグイン、rx 経路、NAT44 in/out とプール、identity、内向き開始含む双方向パケット注入、繰り返し apply、撤回と撤回反復。アドレスを埋めた by-interface 形式は無効と実測）と agent テストまで。FRR/linux-cp 側はローカルでプローブ不可（抽出ツリーの linux_cp は libnl 欠落でロード不可）：FRR が dummy デバイス静的経路をインストールし linux-cp が FIB に入れないことと、P6-06b が到達しなかった F26 arc 再 attach 確認は第10弾の実機再検証。P6-06b はそれまで FAIL のままで ED-02a.2 の LAN-NAT 脚は未合格。子項目合格は記録せず、件数は親21件で不変。 **第9弾反映（パッチ134、2026-12-18）**：媒体は同じ単一 VM netns 版（本人の VirtualBox VM、Ubuntu 26.04、virtio/veth、FRR 制御プレーン、管理ワークフロー通し、2026-12-18 実行）。判定は記録どおり：P6-06c kernel LAN-NAT 1:1 は AF-XDP 脚と同一保存ルール（パッチ126統一形式）で PASS（双方向 ping、iperf3 463/502 Mbit/s、繰り返し apply 冪等、撤回綺麗——F30 修正を実機確認）。AF-XDP⇔kernel プレーン切替は cleanup・状態手術なしで双方向PASS（両 apply 200、管理経路無事——F29 修正を双方向で実機確認）。P6-06b AF-XDP LAN-NAT 1:1 は FAIL F33（パッチ124の広告が実スタックで壊れ、FRR Null0 が linux-cp 経由で FIB drop として同期され rx 経路を上書きし、NAT44 out2in が内向き開始を落とし、文脈なし撤回行が以降の apply を詰まらせた。手動 vtysh 復旧は合格ではない）。P6-07b AF-XDP QoS は FAIL F34（apply 200 で F28修正確認、だが classify hits 0 で DSCP マーキングも inbound policing も無効）。P6-07c kernel QoS tc HTB は FAIL F35（初回 apply 200 で F31 修正確認、HTB 起動・EF マーキングも出るが IPヘッダチェックサムが壊れ分類 TCP がブラックホール）。F32：`pci:` 接頭辞なしの interface-mapキーが無言で無効だった（F29 残留除去で露見、文書化形式で回復）。F26 arc 再 attach 確認は06b 中断で未到達——解消確認ではない。F27/F28/F31 修正は apply 水準で確認し、F27 広告方式自体が F33。F32〜F35 の修正はパッチ129〜133でコード修正済み（プローブ／unit 検証は各記録どおり）で実機再検証は第10弾待ち。F34 の VLAN タグ付きインタフェース制限と F33 の dummy経路／linux-cp 部分は未プローブのまま。本反映では第9弾判定以上の新規合格を記録しない。ED-02a.1/a.2 は部分合格のまま——第10弾で P6-06/07 が合格しても IKEv2 脚が残る——親項目は1件も閉じず、件数は親21件で不変。パッチ135（2026-12-19）は第10弾発見 F37 の修正：backend の `convert_qos` が QoS パーセントと重みを JSON float で出し、agent が `Value::as_u64` で読んでいたため設定値が無言で既定値に落ちていた（カーネル colour ladder がポリシーの 20/50 でなく 65/80、HTB クラスがフルレート、VPP threshold policer が既定パーセント）。QoS 数値読み取りは両描画で整数値 float を受け付ける。実機再検証は第11弾、子項目合格は記録せず、件数は親21件で不変。同パッチで F36（第10弾 P6-07b FAIL、全テーブル classify hits 0）も修正：記録された診断（送信元形式セッションのみ）は誤りで、切り捨てられた証拠が宛先形式テーブルを隠しており、望ましい状態そのままではピン留め VPP＋NAT44 で双方向 hits する。プローブ実測：既存 binding への policer-classify attach は無言で無視され（retval 0、旧 binding 保持）、detach は旧 head が必須（他は -65）なため、VPP が残ったまま agent が再起動すると apply 成功の裏で分類が陳腐化テーブルを指したままだった。attach は `cli_inband` で読み戻し検証し（`classify_table_by_interface` は別名前空間、`policer_classify_dump` はピン留めビルドで故障、両方実測）、陳腐化 head を先に detach し、変化のない望ましい状態も binding を検証する。AF-XDP のパケットオフセット可能性（classify はバッファ先頭起点で `current_data` を無視）は除外できておらず、第11弾で binding とトレースを捕捉する。P6-07b は FAIL のまま、件数は親21件で不変。**第10弾反映（パッチ136、2026-12-19）**：媒体は同じ単一 VM netns 版（2026-12-18 実行、F32〜F35 実機再検証）。判定は記録どおり：F32 PASS（裸 interface-map キーは警告付き正規化で受理、無効キー・重複キーは起動時名指し失敗）。P6-06b AF-XDP LAN-NAT 1:1 PASS（F33 再設計を実機確認——未プローブだった FRR dummy 経路／linux-cp 部分、identity mapping、双方向トラフィック、F26 arc 再 attach 単一確認含む）。P6-07c kernel QoS tc HTB PASS（F35 修正を実機確認。逆向き policer 区別なしの観測は F37 となりパッチ135で修正、再検証待ち）。P6-07b FAIL F36（修正はパッチ135、実機再検証は第11弾待ち）。ED-02a.1 は IKEv2 脚未実施で部分合格のまま、ED-02a.2 は P6-07b と IKEv2 が残り部分合格のまま、親項目は1件も閉じず、件数は親21件で不変。パッチ137（2026-12-19）は第11弾発見の2件をコード修正し、実機再検証は第12弾待ちで、合格は記録しません。F38：Edge Ansible の `edge_strongswan` 既定パッケージ集合（`strongswan-swanctl`＋`strongswan-charon`＋`charon-systemd`）は Ubuntu 26.04 で`strongswan-charon` と `charon-systemd` が Conflicts し解決不能で、opt-in 初回実走が導入前に失敗しました。既定は第11弾でラボ側上書きにより実機で通った2パッケージ集合（`strongswan-swanctl`＋`charon-systemd`）にしました。F40：backend syncgen は IKEv2 のike/esp spec に原典の `integ-alg` を出しますが agent は静的 SA 側の綴り `integr-alg` を読んでいたため、P6-13a（strongSwan PSK、kernel）が名指しで apply 失敗しました。agent はswanctl／VPP 両描画で正規綴りを読むようになり、保存文書向けに旧綴りも受理します。syncgen↔agent のフィールド名監査（ikev2／tunnel／qos 面）では同種をもう1件見つけました：トラフィックセレクタのポートは保存 peer モデルで文字列であり syncgen がそのまま通しますが、agent は JSON 数値しか読まず、セレクタを無言で全範囲に広げていました。両 TS 描画で文字列を受理します。QoS キーと残りの tunnel キーは一致し、出ているが読まれていないキー（`mode`、`local/remote-device-id-type`、peer の `urls`／`ips`、`remoteBandwidthMbps`）は綴り不一致ではないためここに記録して残します。P6-13b（証明書形式）は資格情報プロビジョニング未実装のため未実施で、実装するかは本人の判断事項としてここに記録します（前提にしません）。ED-02a.1 は部分合格のまま（13a 再検証と 13b が残る）、件数は親21件で不変。 パッチ138（2026-12-19）は第11弾発見 F39 をコード修正し、実機再検証は第12弾待ちで、合格は記録しません。P6-13e（VPP ikev2、AF-XDP）は profile `tunnel_1` 作成後に proposal 行で apply 失敗し、profile はトンネル撤回の後も残留しました。撤回キャプチャには PSK が平文で出ました（証拠は伏せ字化、PSK はローテーション済み）。VPP IKEv2 面全体をピン留め VPP 27.02 に対してプローブしました（CLI help、設定ごとのバイナリ API 作成／設定／再設定／削除／再削除、不在 profile と不正値の retval）。proposal はキーサイズ明示のピン留め CLI 構文で描画され、キーサイズは spec フィールドまたは暗号名から導出します（旧描画は落としており、モデル上の AES-256 が AES-128 を提案していました）。モデル上の識別タイプは推論ではなく運び、IKE PRF は dump 読み戻しで確認した CLI 定数 `hmac-sha2-256` です（従来は integrity ID の複写で、`hmac-sha2-256-128` では PRF transform ですらありませんでした）。検証は CLI の暗号／integrity 規律を描画時と事前検査で鏡写しし（バイナリ API は任意の transform ID を retval 0 で保存します）、セクション失敗時はその実行で作った profile を削除し、撤回は add 行が無くても撤回対象 IKEv2 行が名指しする profile を削除します（不在削除は実測 -1 で成功分類済み）。秘密値はエラー、op debug 出力、診断キャプチャで伏せ字化します——ピン留め `show ikev2 profile` は PSK を平文表示します。ED-02a.2 は部分合格のまま（P6-07b と 13e が残る）、件数は親21件で不変。パッチ139（2026-12-19）は F36 機構2をコード修正し、実機再検証は第12弾待ちで、合格は記録しません。第11弾は機構1を否定しました（binding 読み戻し正常、`ip4-policer-classify` は43,752パケット処理、hits は依然0）。ノードはパケットの current-data オフセットを無視して `b->data` 起点でハッシュし（ピン留め27.02逆アセンブル）、AF-XDP は Ethernet ヘッダを `b->data` の256バイト先に置きます——プラグインの UMEM `frame_headroom` は256（`sizeof(vlib_buffer_t)`、逆アセンブル実測）でカーネルが `XDP_PACKET_HEADROOM`（256）を加えるため、パケットは buffer+512、`b->data` は buffer+256 です（`current_data` 256、他の全消費者は尊重）。全 classify テーブルが両ウィンドウ（`skip_n_vectors` 1と17）に存在し、同一セッションが同じ policer を指してチェーンされるためプレーン／インタフェース種別の鍵付けは不要で、DPDK／ED-18a ハイブリッドは従来の第1ウィンドウを保ちます（af-packet 入力はパケットを `b->data` に置く、逆アセンブル実測。DPDK プラグインはピン留めツリーに無いが、そのウィンドウは不変で先頭のまま）。VLAN タグ付き形式（+4バイト、F34）は両ウィンドウとも外れ、記録済みの制限です。ピン留め VPP でオフセット模擬パケットのプローブ：skip-1 のみは双方向ミス、skip-17 は EF マーキング付きヒット、二重チェーンは両配置とも双方向ヒット。256バイトのオフセットはピン留め定数からの導出で実 AF-XDP 経路では未実測のため、第12弾で確認が必要です（skip-17 テーブルの hits）。ED-02a.2 は部分合格のまま（P6-07b と 13e が残る）、件数は親21件で不変。**第11弾反映（パッチ140、2026-12-19）**：媒体は同じ単一 VM netns 版（2026-12-19 実行、F36／F37 再検証＋IKEv2 P6-13）。判定は記録どおり：カーネル逆向き policer（F37）は PASS で P6-07c に退行なし（low 約21.8 対 high 約54.3 Mbit/s、EF tos 0xb8、AF11 tos 0x28、ECN 不変、bad cksum 0 件、TCP 完走）——本弾で記録する合格はこれのみ。P6-07b AF-XDP QoS は F36 機構2として再び FAIL（binding 読み戻し正常、`ip4-policer-classify` は43,752パケット処理、classify hits は全表0、DSCP 0。機構1は否定）。P6-13e（VPP ikev2、AF-XDP）は F39 で FAIL、P6-13a（strongSwan PSK、kernel）は F40 で FAIL（いずれも名指しで apply 失敗）。Ansible strongSwan opt-in の初回実走では F38（既定パッケージ集合が解決不能）が露出した。P6-13b（証明書形式）は資格情報プロビジョニング未実装のため未実施で、実装するかは本人の判断事項。F38〜F40 と F36 機構2の修正はパッチ137〜139でコード修正済み（上記記録どおり）、実機再検証は第12弾待ちで、F37／P6-07c 以外の合格は記録しない。ED-02a.1 は部分合格のまま（P6-13a 再検証と P6-13b 判断が残る）、ED-02a.2 は部分合格のまま（P6-07b と P6-13e が残る）、親項目は1件も閉じず、件数は親21件で不変。パッチ143、2026-12-19）**：媒体は同じ単一 VM netns 版（2026-12-19 実行、F38／F40／F39 と F36 機構2の実機再検証）。判定は記録どおり：F38 は PASS（Ansible `edge_strongswan` 既定集合 `strongswan-swanctl`＋`charon-systemd` 6.0.4-1ubuntu3.2 が上書きなしで導入され active）。P6-13a（strongSwan IKEv2 PSK、kernel）は PASS で F40 修正を実機確認（SA ESTABLISHED／CHILD INSTALLED、AES_CBC-256/HMAC_SHA2_256_128、トンネル経由の双方向 ping、ESP in/out とも増加、撤回クリーン）。P6-07b（AF-XDP QoS）は新規 F41 で FAIL：hits は skip-17 テーブルのみ（42,174／80,968／198,078／230,159、skip-1 は全て0）でパッチ139の256バイト offset 導出を実機確認し、inbound policing 区別も出た（low 約10.5 対 high 約65.6 Mbit/s）が、mark-and-transmit policer のconform カウンタ増加にもかかわらず DSCP マーキングがワイヤに出ない（両フローとも tos 0x0）——policer のマーク書き込みが `b->data` 起点で+256 の実配置に届いていない疑い。P6-13e（VPP ikev2、AF-XDP）は新規 F42 で FAIL：profile はキーサイズ明示のピン留め構文で描画され（`aes-cbc 256`、F39 構文・鍵長修正を実機確認）、IKE_SA ESTABLISHED／CHILD INSTALLED まで成立したが、ESP は `esp4-encrypt`／`esp4-decrypt`とも全パケット crypto engine error で drop し双方向とも不達（現行 Ansible VPP 構成に動作する IPSec crypto engine が無い）。profile `tunnel_1` の撤回残留も再発し、F39 の撤回残留は継続。F41／F42 の修正はパッチ141〜142でコード修正済み、実機再検証は第13弾待ちで、両脚とも合格は記録しない。パッチ141（2026-12-19）は F41 をコード修正し、実機再検証は第13弾待ちで、合格は記録しません。第12弾で256バイトオフセット導出が実機確認されました（P6-07b の hits は skip-17 表のみ、inbound policing 区別あり、mark policer の conform カウンタ増加）が、DSCP はワイヤに出ませんでした（両フローとも tos 0x0）。policer-classify の mark-and-transmit 書き込みは `current_data` を無視して `b->data + 15` 起点であり（ピン留め27.02逆アセンブルとオフセット模擬プローブ：headroom の TOS バイトがマークされ、分類されたパケットの TOS は不変）、AF-XDP ではマークが UMEM headroom に落ちます。分類と policing は policer-classify に残しアクションは transmit/drop のみにしました（mark アクションの利用者はアプリケーション識別の marker/threshold policer のみ）。既存 reflexion-lannat プラグインの新しい `reflexion-dscp-mark` ノードが `ip4-policer-classify` の後・`reflexion-lannat` の前で、同じアプリケーションルールをパケットの current data で再照合して DSCP を書きます（ECN 保持、チェックサム再計算）。agent はプラグイン dump からインタフェース毎ルールを収束し読み戻し検証と陳腐化インタフェース消去を行い、事前検査はアプリケーション識別 plan に mark ノードを要求します。ピン留め27.02で current_data を進めるプローブノードにより AF-XDP 配置を模擬して検証：オフセット／通常両配置・双方向とも EF マーキング・ECN 保持・チェックサム正常、threshold policing の超過 drop 継続、撤回で元の TOS に復帰。プラグインは両ピン留めツリー（26.06、27.02）でビルド可。mask 形状の異なる重なるアプリケーションルールは mark ノード（形式内は plan 順）と classify チェーン（mask 順）で解決が異なり得ます。重ならないルールは影響なし。VLAN タグ付き形式は両 classify ウィンドウとも外れるままです（F34）。パッチ142（2026-12-19）は第12弾発見 F42 をコード修正し、実機再検証は第13弾待ちで、合格は記録しません。P6-13e（VPP ikev2、AF-XDP）は交渉して CHILD SA をインストールした（F39 の proposal 描画を実機確認）後、全 ESP パケットを "crypto engine error" で落としました。ピン留めパッケージ集合に `vpp-crypto-engines` が無く、登録されていたのは async な `sw_scheduler`（vpp-plugin-core 由来）だけで IPSec async mode は off でした。worker スレッド無しで手動 async-on にしても同じく drop しました。ピン留めツリーを、正確にピン留め版の`vpp-crypto-engines` .deb（md5 がリポジトリ index と一致）でローカルプローブしました：openssl/native/ipsecmb engine を含み、パッケージがあれば既定で登録され（startup.conf stanza 不要）、GRE tunnel-protect 経由のpacket-generator ESP は async mode off・main core のみで綺麗に暗号化します（パッケージ無しでは crypto-engine-error で 4/4 drop）。worker スレッド要件は無く、`vpp_workers` は性能サイジングの選択のままです。Edge Ansible は全 VPP プレーンで同パッケージをピン留め・hold して導入し、変更時は VPP を再起動し、収束宣言の前に同期 engine の登録（`show crypto engines`）を検証します。agent は同期 engine が無い場合にESP を運ぶ plan（IKEv2／静的 SA）を名指しで拒否します。同脚の profile 残留（トンネル削除 apply の後も`tunnel_1` とその IKE/CHILD SA が残り、手動 `ikev2 profile del` で除去）は毎 apply で収束します：ピン留め VPP はSA が上がった状態でも profile を削除できるため（2インスタンス memif プローブ：バイナリ API 削除 retval 0、profile と SA が消え、再削除は分類済み -1。half-open と両側 initiate の形でも同様）、agent は結果 plan が名指ししなくなった agent 所有の `tunnel_<id>` profile を `ikev2_profile_dump` 読み戻し（名前のみ、行内のauth データは決して読まない、F39）から削除し、一覧の再読みで検証して、効かなければ apply を名指しで失敗させます。運用者の profile には決して触れません。ED-02a.2 は部分合格のまま（P6-07b マーキングと13e が残る）、件数は親21件で不変。パッチ144（2026-12-19）は第13弾発見 F43 をコード修正し、実機再検証は第14弾待ちで、合格は記録しません。第13弾（パッチ143＋122a ツリー）では F41 の mark ノード付きで P6-07b を実行し、qos-on 適用・両インタフェースへの mark ルール投入・marked カウンタ増加は確認できたものの、QoS 有効化で全トラフィックが止まりました（iperf は SYN 再送のみ、ping 100% loss、WAN キャプチャ0パケット、NAT44 の `non-SYN packet try to create session` と `unsupported ICMP type` が増加。qos-off で復旧、qos-on で再現）。機構はピン留め27.02で classify chain＋policer＋mark＋NAT44 の複合経路を AF-XDP 配置でプローブして確定：`ip4-sv-reassembly-feature` が NAT44 向けに L4 ポート・プロトコル・TCP フラグ／ICMP type・シーケンス番号をバッファ opaque（`ip.reass`）へキャッシュし、上流制約で `ip4-policer-classify` の前に走ります。その policer-classify が classify エントリの `opaque_index`（プログラム値 ~0）と hash をキャッシュ末尾へ上書きするため（`l2_classify.opaque_index`／hash が `save_rewrite_length`／`ip_proto`／`icmp_type_or_tcp_flags`／フラグメントビット／`tcp_seq_number` と重なる。dump ノードプローブでプロトコルとフラグ／type が 0xff として読まれ、ポートは無傷、`current_data` も正しいことを確認）、NAT44 slowpath が新規セッションを全て拒否し、既存セッションとマーキングカウンタは正常に見えていました。mark ノード追加前は arc が偶然 policer-classify を `nat-pre-in2out` の後に並べていたため NAT44 が先にキャッシュを読み第12弾は通過しましたが、ノード登録でその無制約な順序が反転しました（A/B プローブ：reflexion プラグイン無しでは arc は sv-reassembly、nat-pre、policer でトラフィック通過、有りでは sv-reassembly、policer、mark、nat-pre で新規セッション失敗）。mark ノードを reassembly feature の前に置く順序は上流制約と循環し VPP が起動時に arc を拒否するため（プローブ確認済み）、mark ノードを policer-classify の後・`nat-pre-in2out`／`nat-pre-out2in` の前に固定し、上書きされたキャッシュ欄を current data のパケットから reassembly feature が書いた形で再計算します（第一フラグメント形式含む。重ならないキャッシュ済みポートと TCP ack は触りません）。キャッシュのビット配置はピン留めツリー間で異なるため（27.02 には 26.06 に無い `is_fragment` ビットがある）、プラグイン Makefile がツリーのヘッダを探ります。プローブ結果：offset／通常両配置で SYN と ICMP echo が NAT44 を通過し、EF/AF11 が双方向とも ECN 保持・チェックサム正常でワイヤに出て、撤回／再適用クリーン、NAT 無し形式も影響なし。プラグインは両ピン留めツリーでビルド・ロード・スモーク合格。mark ノード無しで classify のみ attach した場合は上流の opaque 競合が残ります（セッションはルールがある所にしか存在しないため agent は attach と mark ルールを常に対で投入します）。ED-02a.2 は部分合格のまま（P6-07b 再検証と P6-13e が残る）、件数は親21件で不変。パッチ145（2026-12-19）は第13弾発見 F44 をコード修正済みとし、実機再検証は第14弾待ち、合格記録なし。13e のトンネルトラフィック不達は別発見 F45 として記録します。F44：トンネル apply の1・2回目は、watchdog で殺された FRR を systemd が再起動している間に `vtysh apply failed: failed to connect to any daemons` で502になりました（2回目は DIA 経路の撤回で）。watchdog 1分はディストロ unit の値で Edge Ansible は設定しておらず、引き上げは本物のハングを隠すだけのため drop-in は追加せず、以下の agent 側の耐性が修正です。VPP トンネルは投入済みで半端な状態となり、1・2回目で通ったように見えた順方向 ping／iperf は実際には撤回できなかった DIA 経路を通っていました。再起動後は linux-cp の DIA 経路が200の apply を1回挟んでも VPP FIB に戻らず、2回目で戻りました。修正：何も変更する前の FRR 事前確認（vtysh 接続経路での zebra 読み取り）、観測された到達不能結果だけを事前確認・撤回・apply・write で有限再試行（90秒予算、watchdog＋再起動を覆う。他の vtysh 失敗は即時）、使い切れば何も投入せず名指し失敗、apply 後の FIB 読み戻し（plan の静的経路がすべて30秒以内に解決済みエントリとして VPP FIB に現れなければ名指し失敗し、次の sync が FRR 設定全体を再投入。LAN NAT の dummy デバイス広告経路は除外。その VPP 形式は CLI 経路のため）。FIB 形状はピン留め27.02でプローブ済み（不在時は被覆する drop 既定が描画され、0.0.0.0/0 自体も同様）。F45：3回目（FRR 安定、apply 200×2、profile 正描画、SA 成立、ESP encrypt／decrypt 増加、crypto error 0、撤回クリーン）でもトンネルトラフィックは双方向不達で、復号パケットが gre0 で drop していました（drops と ip4 件数が復号件数と一致）。その時点で DIA 経路は撤回済み・トンネル経路は投入済みのため F44 では説明できません。ローカルのピン留め VPP 鏡像プローブは通過します：agent のトンネル形状（loop0 BVI＋GRE TEB のルーティングブリッジ、transport loop1 BVI＋VXLAN、transport アドレスの traffic selector を持つ IKEv2 profile）の VPP 対 VPP、NAT44 in／out＋VXLAN identity mapping 付き、LAN／WAN 入口に AF-XDP offset 配置を模擬した場合のいずれも、クライアントトラフィック双方向通過、送信元未変換、NAT セッションなし。内側宛先 MAC が誤っている場合は gre0 drop（`l2-flood` BVI L3 mac mismatch）を再現するため、linux-cp tap MAC と loop0 BVI MAC の ARP 形式が名指しの容疑ですが未証明です。推測による修正はせず、第14弾でトラフィック前に tap と loop0／loop1 の MAC、対向の 10.100.0.4 ARP エントリ、`show l2fib verbose`、トンネル prefix と 10.100.0.5/32 の `show ip fib`、`show errors` 全文（BVI mismatch／gre／esp 行）、gre0／loop0／loop1 の `show interface`、MAC 付き対向 fwg1 キャプチャ、逆方向1パケットの WAN 入口トレースを取得します。ED-02a.2 は部分合格のまま（P6-07b 再検証と 13e／F45 が残る）、件数は親21件で不変。パッチ146（2026-12-19）は Phase 6 第13弾の結果（2026-12-19、単一 VM netns 版：パッチ141／142修正の P6-07b・P6-13e 実機再検証）を ED-02 と互換マトリクスへ判定どおり反映します。合格した脚はありません。P6-07b（AF-XDP QoS）は新規 F43 で不合格：qos-on apply は200、dscp-mark ルール（EF／AF11、dst／src 両形式、両インタフェース）が投入され marked カウンタも増加しましたが、QoS 有効化でトラフィックが止まりました（iperf は SYN 再送のみで滞留、ping 100% loss、WAN キャプチャ0パケット、NAT44 の non-SYN／unsupported-ICMP カウンタ増加）。DSCP はワイヤに出ず、policing 区別・ECN・チェックサムは未測定です。qos-off で復旧、qos-on で再現し、qos-off 撤回はクリーンでした。F43 の機構（mark ノード登録による feature arc 並び替えの後、policer-classify の opaque 書き込みが NAT44 の読む sv-reassembly キャッシュを上書きする件）とその修正はパッチ144でコード修正済み、実機再検証は第14弾待ちで、合格は記録しません。P6-13e（VPP ikev2、AF-XDP）は不合格：`vpp-crypto-engines` が導入され openssl／native／ipsecmb engine が登録され、SA が成立し、ESP encrypt／decrypt カウンタが増加して crypto engine error は0、撤回も profile／SA 残留なしでクリーンでした——F42 の crypto 部分と F39 の残留部分は実機確認済みですが、これは脚の合格ではありません——しかしトンネル経由トラフィックは双方向とも不達で、別発見 F45 です（機構未証明、第14弾の診断キャプチャ一覧は上記パッチ145に記録）。1・2回目の apply ではF44（FRR watchdog 再起動と apply の競合、linux-cp 経路が VPP FIB へ戻らない件）も出ており、修正はパッチ145でコード修正済み、実機再検証は第14弾待ちです。ED-02a.1 は P6-13b（証明書形式、未実施——資格情報プロビジョニング未実装、本人の判断事項）のみ残り部分合格、ED-02a.2 は部分合格のまま（P6-07b とP6-13e が残る）、閉じた親はなく、件数は親21件で不変です。パッチ147（2026-12-19）は F45 をコード修正しました。第14弾キャプチャ（反映はパッチ148）でドロップ地点が証明されました：復号された内側 GRE（プロトコル47、宛先 transport アドレス）が `ip4-local` 未知プロトコルで全 drop し、復号数と drop 数が完全一致、ARP Reply も同じ経路で落ちるためトンネル対向アドレスが解決しませんでした。ローカルのピン留め VPP プローブで静的 tunnel-mode SA により同じカウンタ署名を再現：ESP 復号は内側パケットを保護 `gre<N>` 受信として配送しますが、そのインタフェースは IP4 無効のブリッジメンバーのため GRE ハンドラ前に `ip4-not-enabled` で落ちます（`ip4-local` 未知プロトコルとして計数）。平文 GRE と VXLAN 内 GRE は配送され、VPP 対向は transport-mode 配送を交渉するため VPP 対 VPP 鏡像は通過し、strongSwan 対向（同形のカーネルプレーン xfrm tunnel-mode 対向も）が失敗していました。修正は PSK 静的 SA と IKEv2 の両トンネル構築で `set interface unnumbered gre<N> use loop<M>`（transport loopback のアドレス借用）を描画します。同表面の監査で保護 GRE 形式はこの2件のみ、カーネルプレーンは影響なし。ピン留め 27.02 でプローブ証明：VXLAN 内 tunnel-mode ESP の内側 GRE が LAN へ配送、送信暗号化をキャプチャ、transport loopback の ARP Reply と IKE UDP 配送に影響なし、行追加後も VPP 対 VPP 鏡像は通過。CLI 形式・再適用冪等性・GRE 削除包含（撤回行不要、撤回マッチャに腕追加）は両ピン 26.06／27.02 で確認。transport アドレス自体を GRE に割当てる案はプローブで不可でした。実機再検証は第15弾（P6-13e をクリーン状態から、トンネル双方向）で、ここでは脚の合格は記録せず、第14弾反映後の ED-02a.2 は P6-13e のみ残り部分合格、件数は親21件で不変です。パッチ148（2026-12-19）は Phase 6 第14弾結果（2026-12-19、単一 VM netns 版：パッチ144／145修正の P6-07b・P6-13e 実機再検証）を ED-02 と互換マトリクスへ判定どおり反映しました。P6-07b（AF-XDP QoS）は合格：QoS 有効状態で新規 ping が NAT44 を通過して 3/3、iperf も流れ、DSCP がワイヤに出て（EF tos 0xb8、AF11 0x28、対象外 0x0）、ECN 保持（0x02 → 0xba）、bad チェックサムなし、skip17 classify hits と marked カウンタ増加、policing 区別（逆向き low 10.4 対 high 70.1 Mbit/s、撤回後 479 Mbit/s に復帰）、arc 順序 sv-reassembly → policer-classify → dscp-mark → nat-pre の読み戻し、繰り返し qos-on 冪等・qos-off 撤回・再適用クリーンで、F43 修正の実機確認です。逆向き NAT44 inbound 開始 ICMP loss は合格条件外として記録。P6-13e（VPP ikev2、AF-XDP）は F45 で不合格：F44 脚は修正の実機確認（FRR 再起動直後の tunnel apply が 502 なしで 200×2 収束、DIA・トンネル経路とも FIB に在り——部分結果であり脚の合格ではない）、SA 成立、ESP encrypt／decrypt 増加（35／33）、crypto engine error 0、撤回クリーンで DIA 復旧したが、トンネルトラフィックは双方向とも不達のままでした。F45 のドロップ地点は証明済み：復号内側 GRE（プロトコル47、宛先 10.101.0.4）が全て `ip4-local` 未知プロトコルで drop し復号数と drop 数が完全一致、トレースは af_xdp-input → vxlan4-input → esp4-decrypt-tun で gre0 前に終了、ARP Reply も同経路で落ち 10.100.0.5 が解決しませんでした。機構（tunnel-mode 復号が内側パケットを IP4 無効の保護 GRE へ配送）と修正はパッチ147でコード修正済み、実機再検証は第15弾で、13e の合格は記録しません。ED-02a.1 は P6-13b（証明書形式、未実施——資格情報プロビジョニング未実装、本人の判断事項）のみ残り部分合格、ED-02a.2 は P6-13e のみ残り部分合格、閉じた親はなく、件数は親21件で不変です。パッチ149（2026-12-20）は Phase 6 第15弾結果（2026-12-20、単一 VM netns 版：パッチ147の F45 修正の P6-13e 実機再検証、クリーン状態から単独実行）を ED-02 と互換マトリクスへ判定どおり反映しました。P6-13e（VPP ikev2、AF-XDP）は合格：クリーン状態から tunnel apply 200×2、profile `tunnel_1` 正描画（aes-cbc 256、protected tunnel gre0、responder loop1）、SA 成立（対向 strongSwan ESTABLISHED／CHILD INSTALLED、ESP:AES_CBC-256/HMAC_SHA2_256_128）、トンネルトラフィック双方向成立——F45 修正の実機確認。ping は双方向通過（本脚は初回 ARP 解決分のみ落ち順2/3・逆1/2、補完脚は warmup 後順逆とも3/3・0% loss）、iperf3 双方向完走（本脚逆168 Mbit/s、順は control reset で未測定。補完脚順102/97.2・逆163/161 Mbit/s）、ESP 双方向増加（encrypt 7,181／decrypt 81,585、対向 in 7,176／out 81,582 と一致）で crypto engine error 0、`ip4-local` 未知プロトコルは増加なし（errors 全文に当該行自体が無い。第14弾は復号数と完全一致で増加）、gre0 rx 増加（本脚81,582、補完脚94,042）、10.100.0.5 は neighbor 表と FIB（`ipv4 via 10.100.0.5 loop0`）で解決。フルサイズ ping（-s 1400 -M do）は PTB 応答（Frag needed、mtu=1400、トンネル MTU どおり）。2回目 apply は冪等（200、SA 再交渉後 ping 3/3、profile 同形）、撤回クリーン（profile／SA 残留なし、GRE tunnel なし、両脚とも DIA 復旧 ping 3/3）。新規欠陥なし。ED-02a.2 はこれで残り脚なし（P6-03b/04b/05b/06b/07b/13e が単一 VM netns 範囲で全て合格）、ED-02a.1 は P6-13b（証明書形式、未実施——資格情報プロビジョニング未実装、本人の判断事項）のみ残り部分合格。ED-02 自体は開いたまま（DPDK トラフィック脚、cradle、multilink 等の他変種が残る）、閉じた親はなく、件数は親21件で不変です。 G1/G2/G3（パッチ150）：第16弾で物理インタフェース OSPF 指定の未描画（G1）、BGP `sendCommunity` の無言脱落（G2）、LAN NAT 無しでの再配布 route-map 参照の宙浮き（G3、実 FRR は受理）を確認し、いずれもパッチ150でコード修正済み（syncgen routing 正規化、agent のカーネル／VPP-AF-XDP FRR 両プレーンと zebra-rs area 項目への描画、kind 文字列 send-community＋bool 形式受理、BGP 設定時の route-map 骨格常時描画、境界監査による同族脱落の修正）。実機再検証は第17弾待ち（P6-11a の `ospf.custom` 回避策なしインタフェース指定 OSPF 隣接、send-community 読み戻し、P6-11b/11d はその判定どおり）で、コード修正のみで ED-02d の脚が合格することはありません。 F46（パッチ151）：第16弾 P6-11b は、NAT44 out2in が `ip4-lookup` より前に走り WAN アドレス宛制御ユニキャストを落とした（BGP SYN-ACK/IKE/BFD UDP は `no translation`、OSPF DBD proto 89 TTL 1 はトランジット転送で ICMP time-exceeded）ため AF-XDP で BGP Connect・OSPF ExStart 止まりでした。パッチ151でコード修正済み：WAN アドレスの address-only NAT44 identity mapping（セッション・静的マッピング優先と LAN 内向き遮断をプローブ確認）＋プラグインの `reflexion-local-control` ノードが NAT44 変換不能プロトコルのローカル宛を `nat-pre-out2in` 前に `ip4-lookup` へ振り分け。ピン留め VPP 複合プローブと両ピン smoke は合格、linux-cp tap から FRR への跳躍はローカル未プローブ。実機再検証は第17弾（P6-11b の OSPF Full／BGP Established／カーネル＋VPP FIB 経路、DIA/LAN-NAT/QoS 退行、2回目 apply、撤回）待ちで、コード修正のみで ED-02d.2 が合格することはありません。 第16弾（2026-12-20、単一VM netns範囲、パッチ152反映）：P6-11a FRR kernel（ED-02d.1/ED-14a）はPARTIAL（`ospf.custom`経由でOSPF Full/DR・BGP Established・プレフィックス双方向交換・`get-bgp-status`実データ・FRR再起動なしの変更収束・2回目apply冪等・撤回クリーン。ただし物理IFのOSPF指定は描画されず隣接なし（G1）、再配布の対向可視性は未証明）。P6-11b FRR AF-XDP（ED-02d.2/ED-14b）はFAIL F46（WANアドレス宛BGP/OSPFユニキャストがNAT44 out2in/ip4-localで落ち、OSPF ExStart止まり・BGP Connect・対向プレフィックスは両FIB不在）。P6-11d（ED-02e）はPARTIAL（生成名`flexiwan-`を両プレーンで保持、G3未定義route-map参照を実FRRが受理。11b不合格のため単独確定は保留）。P6-16a trace（AG-09a.1）はPARTIAL（実trace返却・`af_xdp-input`受理・武装解除確認、無交通empty list未証明）。G2（`sendCommunity`無言脱落）は両プレーンで実機確認。G1/G2/G3はパッチ150、F46はパッチ151でコード修正済みだが実機再検証は第17弾待ちで、判定結果は格上げしない。第17弾脚：11a IF-OSPFのみ＋send-community読み戻し＋再配布対向可視性、11b Full/Established/FIB/ping/arc読み戻し/撤回、11d skeleton、16a無交通empty list＋iperf交通trace。 未決親21件不変、閉じた親なし。 第17弾（2026-12-20、単一VM netns範囲、パッチ155反映）：P6-11a FRR kernel（ED-02d.1/ED-14a）はPASS（IF-OSPFのみでnetwork行＋cost描画・G1実機確認、OSPF Full/DR・BGP Established・プレフィックス双方向交換・client ping双方向3/3、`sendCommunity`両形式読み戻し・G2実機確認（保存true→否定行なし＋(all)、保存"both"→`no ... send-community large`＋(extended)、隣接維持）、再配布対向可視性は補完脚で証明（LAN側gatewayの198.51.100.0/24が対向external表`N E2 ... via 10.10.1.1`とRIBにインストール。gatewayが対向自身の203.0.113.0/24形状はAS-external LSAが対向databaseまで到達したがexternal表・RIBに入らず、形状側の問題として切り分け、機構は推定でforwarding address直接キャプチャ未取得）、`get-bgp-status`実データ、FRR再起動なし収束、2回目apply冪等、撤回クリーン・DIA復旧。ED-02d.1/ED-14aは単一VM netns範囲で合格、ED-02d全体はd.2/d.3で開いたまま）。P6-11b FRR AF-XDP（ED-02d.2/ED-14b）はFAIL F47/F48（F46部品は実機確認：identity mapping存在、arc ip4-sv-reassembly-feature→reflexion-local-control→nat-pre-out2in読み戻し、divertedカウンタ増加、汎用TCP双方向成立、第16弾のConnect/ExStartからBGP OpenSent・OSPF Exchangeまで進展。F47：linux-cp tap MTU 9000が保存1500に反映されずapplyで9000へ復帰し、MTU 9000広告のOSPF DBDを1500対向が拒否してExchange/ExStart止まり。手動1500化は診断のみでFull・両FIB経路・ping成立を証明。F48：MTU修正後もBGP OpenSent（msgRcvd 0）で対向OPENがbgpdに届かずACKなし・再送。機構訂正：OPENはtapにも到達しておらず、第17弾記録の交錯tcpdumpによるvpp0到達帰属は誤りで、NAT44 out2inの裁定前TTLチェックがWANアドレス宛TTL 1パケットをICMP time-exceededで落とすことがパッチ154プローブで証明済み。本脚ではping双方向100% loss・対向プレフィックス不在、撤回クリーン・DIA復旧。観測として記録：プレーン切替後host vethが手動link-upまでDOWNのまま残った（機構未確定））。P6-11d（ED-02e）はPARTIAL（両プレーンでroute-map本体がLAN-NAT無しでも存在・G3実機確認、生成名保持・`show route-map`確認。ただしmatch先ACL本体不在でbgpd journalにNO_MATCH、骨格はroute-mapのみ。11b不合格のため単独確定保留）。P6-16a trace（AG-09a.1）はPARTIAL（静穏窓で無交通応答分離も`[]`ではなく`["No packets in trace buffer"]`、実trace返却・武装解除確認、iperfは11b不通で未成立）。F47＋11d ACL本体＋16a空リスト形状はパッチ153、F48はパッチ154でコード修正済み、実機再検証は第18弾待ちで判定は格上げしない。未決親21件不変、閉じた親なし。 F47（パッチ153、ED-02d）：第17弾で linux-cp tap MTU が保存値1500に対して VPP 既定9000のままであることを発見（`mtu` は add-interface リクエストへ渡るが誰も消費せず、手動修正も次回 apply で9000へ復帰、MTU 9000広告の OSPF DBD を1500対向が拒否。手動1500化で Full・両FIB経路・ping成立を実機証明）。パッチ153でコード修正：変換器が MTU（既定1500、不正値は名指し失敗）を `lcp create` 前に VPP インタフェースへ、カーネル系ではカーネルデバイスへ描画し、agent が CLI 後に tap 側を明示設定して両側読み戻し（不一致はルーティング開始前に名指し失敗）、プラン離脱時は1500へ復元。同族監査で Edge Loopback・カーネル所有素形式・明示MTUローカルtapも描画。未修正として記録：bridge BVI MTU はメンバーによらず1500固定、NM管理デバイスは MTU プロパティでなく件数注記、AF-XDP/af-packet ホスト netdev MTU は Ansible 所有で保存値と乖離し得る、保存 `mtu` はインベントリ事実として上書きされるため運用者ジャンボ設定は判断まで持たない。MAC は linux-cp が VPP インタフェースから導出し保存MAC設定も無いため伝播不要。再配布 access-list の空時 `deny any` 本体（P6-11d NO_MATCH journal）と空トレースの空リスト化（P6-16a）も同パッチ。実機再検証は第18弾待ち（P6-11b 手動修正なしで tap/VPP MTU が保存値・OSPF Full・冪等・撤回復元、P6-11d ACL本体と journal 無し、P6-16a 無交通空リスト）で、コード修正だけで ED-02d 脚は合格せず、F48 は別ステップ。 F48（パッチ154）：第17弾 P6-11b は BGP OpenSent・OSPF Exchange まで進んだが（F46 の identity mapping と local-control arc 読み戻し、汎用 TTL 64 TCP 双方向）対向 BGP OPEN が届かなかった（msgRcvd 0、ACK なし、再送。記録の vpp0 キャプチャ帰属は交錯キャプチャでは裏付けられず、ip4-icmp-error／null-node カウンタはキャプチャ窓の OPEN 再送2回分ちょうど増加）。機構はピン留め VPP で証明済み：bgpd は接続済みソケットに IP_TTL 1 を設定しハンドシェイクは既定 TTL、NAT44 out2in はセッション・静的マッピング・identity mapping の裁定前にトランジット TTL チェックを適用するため、WAN アドレス宛 TTL 1 パケットは全て（TCP/UDP/ICMP、SYN 含む）ICMP time-exceeded で死ぬ。LAN セッション戻り・静的フォワードも TTL 1 で同様、TTL 64 では両方変換される。パッチ154でコード修正：reflexion-local-control がローカル宛（パケット FIB の local /32）TTL 1 パケットも ip4-lookup へ振り分け、別カウンタ（ttl-1 local-destined packets diverted to lookup）で数える。TTL 2 以上は NAT44 裁定のまま、TTL 1 のセッション／静的パケットは time-exceeded の代わりにローカルスタックへ punt される（従来も未配送、記録済み）。F46 ノードのバッファ ip.fib_index（save_protocol 共用体）読みも vlib_buffer_get_ip4_fib_index へ置換（TTL 1 TCP 到達でクラッシュ、プローブで捕捉）。両ピンプラグインビルド警告なし、複合プローブ合格、linux-cp tap から bgpd への跳躍はローカル未プローブ。第18弾で実機確認済み（P6-11b BGP Established・msgRcvd 9、ttl-1 diverted カウンタ 3→15→40 増加、ip4-icmp-error 不変、OSPF Full/DR、カーネル＋VPP FIB 経路、順方向 client ping／iperf、2回目 apply 冪等、撤回クリーン・DIA 復旧。逆向き開始 ping のみ未達で脚は PARTIAL、ED-02d.2 は合格しない）で、コード修正だけで ED-02d.2 は合格しない。 第18弾（2026-12-20夜、単一VM netns範囲、パッチ156反映）：P6-11b FRR AF-XDP（ED-02d.2/ED-14b）はPARTIAL（合格条件のほぼ全てを手動修正なしで確認しF47/F48修正を実機確認：保存mtu 1500に対しVPP IF・linux-cp tapとも1500で手動修正なし、OSPF Full/DR・BGP Established（msgRcvd 9・pfxRcd/Snt 1・`get-bgp-status`実データ）、ttl-1 divertedカウンタ 3→15→40増加・ip4-icmp-error不変、identity mappingとlocal-control arc保持、192.168.60.0/24がkernel（proto bgp via vpp0）とVPP FIB両方に入り対向も192.168.50.0/24受信、client1→client2 ping 3/3・iperf3 529 Mbit/s、変更収束・2回目apply冪等・撤回残留なし・DIA復旧。未達は逆向き開始pingのみ100% lossで、nat44-ed-out2in-slowpath `no translation` 9→12と3発分ちょうど増加し機構確定。WAN NAT44がLANクライアント宛の未承諾inbound開始を落とすのはNAT意味論としては通常動作だが、BGPでLANを広告する構成との整合は本人判断事項で欠陥番号は付けず判断事項として記録。合格条件「client ping双方向」を開始方向両方と読む限り未証明のため第18弾判定はPARTIAL。本人決定2026-12-21（パッチ157）：明示`wanNatEnabled=True`下の逆向き開始ping遮断は原典flexiWAN意味論（WAN NATとOSPF/BGP広告は独立、未承諾inboundは既定で遮断、inbound到達はedgeAccess／portForward／nat1to1の明示規則でのみ開く。広告プレフィックスが自動で到達可能になる規則は原典にない）として受容し本脚ではN/A。広告プレフィックスへのidentity mapping自動追加は、広告LAN全体がWAN側から未承諾到達可能になるセキュリティ後退＋原典逸脱として不採用。P6-11b合格条件は順方向交通＋広告・収束（隣接／セッション、プレフィックス交換、カーネル＋VPP FIB投入、順方向ping／iperf、変更収束、冪等、撤回、DIA復旧）に狭め、全て第18弾で確認済みのためED-02d.2/ED-14bは単一VM netns範囲で合格。双方向開始が要るrouted-WANは`wanNatEnabled=false`か明示inbound規則で表し、`wanNatEnabled=false`で逆向きpingが通る確認脚は任意で次弾に同乗可（合格条件ではない）。ED-02d全体はd.3（DPDK未実施）で、ED-02／ED-14は他脚で開いたまま）。P6-11d（ED-02e）はPASS（再配布ACL本体`deny any` 2件をrunning-config保持＝パッチ153実機確認、このFRR版は`show access-list`がUnknown commandのためrunning-config読み戻し、本弾時間帯の新規NO_MATCH journalなし、骨格・生成名保持維持。ED-02eは単一VM netns範囲で合格、実機での定数確認は範囲外のまま）。P6-16a（AG-09a.1）はPARTIAL（無交通`traces:[]`を静穏窓で2回確認＝パッチ153実機確認、ping交通で実trace 10件・武装解除、iperf交通中はverb 3回とも`[]`で手動vppctlでもデータ捕捉なし＝新規欠陥候補F49・VPP捕捉挙動・機構未証明）。閉じた親なし、親21件不変。  ED-02b 注記（パッチ159）：稼働中 agent 下の VPP 再起動後の multilink 収束は dump 照合による記録無効化＋全体再投入として実装済み。実機再検証は P6-08b/c 交通脚と共に第19弾待ちで、ED-02b 子項目の合格主張は無い。F23 注記（パッチ160）：本人決定2026-12-21で (a) 検知のみ・自己回復なし。AF-XDP プレーンの毎 apply 冒頭（F18 link-up 再表明の後、何も投入する前）に、列挙 netdev の現在インスタンスが XDP プログラムを持つことを `ip -details link show dev <name>` で確認し、無ければ名前付きで apply を失敗させます（集約、何も適用しない。インタフェース再作成も VPP 再起動もしない）。プログラム無し形は netns 内 veth で実測（iproute2 6.1.0）、付着形は第4弾で `bpftool net list` により観測した文書化された iproute2 描画です（bpftool は Edge Ansible 未導入のため agent 既存の `ip` を使用）。期待プログラム名／tag は未捕捉のため固定せず、存在のみ証明します。同型監査：DPDK は NIC を完全所有し問い合わせる kernel netdev が無く（稼働中 VPP 下の PCI デバイス消失は別形として記録のみ）、af-packet hybrid は ED-18a 事前検査で netdev を証明済みですが陳腐化 PACKET ソケット同型には読む XDP プログラムがありません（記録のみ）。実機確認は第19弾（2026-12-21、単一VM netns範囲）で PASS：健康時は p6-lan1／p6-wan-a とも `prog/xdp xdp_dispatcher` tag `ba2e1a15f08cd656` で ping 3/3。稼働中 VPP の下で p6-wan-a を再作成すると XDP プログラム無しになり、apply は対象 netdev 名付き HTTP 502 で失敗し（`AF_XDP attachment check failed (nothing applied): ... carries no XDP program; ... (finding F23) -- restart VPP ...; the agent detects this and does not heal it`）、何も適用されず交通は100% loss で、成功の嘘は無かった。VPP 再起動で xdp_dispatcher が同 tag で再付着し、直後の初回 apply は古い API ソケットで失敗（発見事項 F51、パッチ165でコード修正済み）、2回目 apply 200 で ping 3/3 に復旧。検知のみの決定は実機検証済みとして閉じ、自己回復は同決定により未実装のまま。閉じた親はなく、親21件不変。発見事項 F52（第20弾、2026-12-22）：multilink 脚はマッチ・カウントするが操舵パケットがどちらの WAN へも出なかった。機構はピン留め VPP 27.02 への注入プローブ（第20弾プラグイン）で証明済み：fwabf リンク DPO はリンク追加時の1回きりの `fib_path_list_contribute_forwarding` スナップショットでFIB child／back-walk 更新が無く、load-balance bucket のnext-node がその時点の解決状態で凍結していた——ゲートウェイ隣接未解決なら `ip4-arp`（解決後も`ip4-load-balance -> ip4-arp -> ip4-drop` で "ARP requests resolved" がパケット毎 +1、実機シグネチャそのもの）、アドレス／up 前の追加なら drop。隣接解決は adjacency をその場で完成させるだけで再寄与せず、agent は不変リンクを再追加せず、解決後のリンク del＋再追加でのみ治り、隣接解決済みで追加したリンクはpriority／swap とも正しく egress した（分類 ACL 付きも同様）ため順序依存の欠陥。パッチ167でコード修正済み、実機再検証は第21弾待ち：shim が `reflexion-fwabf-link` FIB ノード型を登録（`fib_node_register_new_type` は両ピン版 26.06／27.02 で export 済み——ヘッダと libvnet シンボル表で確認、`shim.c` は両ヘッダでコンパイルでき FIB／DPO シンボルは全て解決）、各リンクを path list の child として追加時登録・削除時除去し、back-walk コールバックが再寄与（`dpo_copy`＋`dpo_stack_from_node`）して shim 表の（fwd, dpo_index, next_node）を差し替え旧 DPO を unlock する。Rust 側は (dpo_index, next_node) キャッシュを全面廃止（shim／datapath／control）し、データパスが状態ロックの下でパケット毎に shim getter で現在の組を読む。検証はピン留め 27.02-rc0~975 への注入：(a) 隣接未解決で追加→解決後に再追加なしで対向 MAC 付きegress、(b) アドレス／up 前追加→後から egress、(c) 解決済み priority／swap が選択 WAN へ egress、リンク del／再追加サイクルもクリーン（7/7）。ツリー内プラグインビルドはプラグイン README 記録の既存理由で 27.02 専用のため、26.06 プラグインロード／交通結果は主張しない。残件（別途設計判断、本パッチ未実装）：キャリアダウン切替——AF-XDP キャリアは VPP ハードウェアリンク状態へ伝播せず priority 順序はリンク品質を無視するため、本修正が治すのは解決状態の変化でありキャリア喪失ではない。合格主張なし、親21件不変。発見事項 F53（2026-12-22）：VPP の binary-API ソケットは startup-config exec が AF-XDP インタフェースを生成するより先に応答する（ピン留め VPP で約7秒の窓を実測）ため、VPP 再起動と競合した初回 apply／restore はまだ存在しないインタフェースへ投入し、`set interface ...` 行は unknown-interface として無言で no-op し、`lcp create` は unknown input で hard-fail して、半端に投入されたプランの上で 502 になっていた。パッチ168でコード修正済み、実機再検証待ち。F44 の有界 pre-flight の前例に従い、VPP プレーンの全 apply の先頭、F18 リンクアップ再主張の後・F23 付着チェックの前にインタフェース準備 pre-flight を置き、結果プランが解決済み VPP 名で名指すカーネル所有でない物理インタフェース全件（placeholder 名は除外）が現れるまで `sw_interface_dump` を 30秒予算・500ms 間隔でポーリングする（各ポーリングは F51 の透過再接続に乗り、dump エラーは最後のエラーを記憶した未準備として扱い、待機は1回だけログする）。予算を使い切ると、何も適用せず、欠けたインタフェース・予算・最後の dump エラー・対処を挙げて名前付きで失敗する。カーネル／cradle プラン、トンネルのみのプラン、カーネル所有デバイスは決して待たず dump もしない。検証は scripted-dump の agent テスト（競合収束、dump エラー後の準備完了、未出現時の名前付き失敗と無適用、待たない形状、F23 との順序）。合格主張なし、親21件不変。発見事項 F54（2026-12-22）：backend の汎用 delete に参照チェックが無く、デバイスのインタフェース・active トンネル・ML ポリシーのルール link がまだ名指ししている path label を削除できてしまい、参照が宙に浮いて保存設定を手で直すまで以降の apply が全て 400 `pathlabel <id> not found` で失敗した。原典 flexiWAN は使用中の削除（および PUT での path label type 変更）を拒否し、400 `Path label is used by N devices, N tunnels, N policies`（ゼロ項は省略）を返す。パッチ169でコード修正済み、実機再検証待ち：汎用 delete の前に組織スコープの `guard_delete` を走らせ、path label は id／name 両照合（インタフェースは id、ML link は name。旧 `labels` キー・flat 形・`{label}`・populated object 形を含む）で原典文言のまま拒否し、`update_pathlabel` の `type` 変更も同じガードで拒否する。同型監査を同パッチで実施：active トンネルが名指しする peer、`interfaces[].monitorInternet` が名指しする link monitor、デバイスのポリシースロットにインストール済み（`install*`）の ML／firewall ポリシー、スロットまたはインタフェース `qosPolicy` 経由の QoS ポリシー、ポリシーの `trafficId`／`appId` が名指しする application identification（文書 id と保存 `id` の両方）、active トンネルが `deviceA`／`deviceB` で名指しするデバイス（文書 id／machine id。単体削除と bulk 削除の両方で、bulk は削除前に全件検証し拒否時は1件も消さない）。原典が拒否時に 500 を返す箇所では reflexion は意図的に一律 400（保存状態との競合であり 500 はサーバ障害に見えるため）で、削除成功は契約どおり 200 空ボディを維持。運用上の影響として撤去手順に記録：順序が重要になり、先に参照を外す（label の割当解除、トンネルの削除・無効化、ポリシーのアンインストール、ML ルールの除去）必要があり、デバイスやトンネルより先に label やポリシーを消す teardown は、黙って参照を浮かせる代わりに途中で拒否される。検証は参照形状全種に対する使用件数カウンタの unit テストと contract テスト（作成→参照→DELETE 400 名前付き→存続確認→type 変更 400→bulk 事前検証→参照除去→全ガード種別 DELETE 200）まで。合格主張なし、親21件不変。P6-13b 証明書プロビジョニングは本人決定2026-12-21・選択肢A原典準拠で実装済み（パッチ161–163）：agent が openssl CLI で RSA-4096 自己署名ペアを端末生成（CN=machineId、360日、秘密鍵0600で端末外・plan・ログに出ない）、strongSwan local.certs と VPP ikev2_set_local_key 投入を描画し、backend は apply 時と毎時ローテーション掃引（30日窓）で生成をトリガーし IKEv2.certificate/expireTime/jobQueued を保存、二段階 modify-tunnel（responder対向→initiator対向→自デバイス）で再配布。再配布の完全証明は両端管理（ED-02a.5、多VM）待ちとして留保を記録。第19弾（2026-12-21）P6-13b は PARTIAL：生成・保存・秘匿は実機合格（RSA-4096、subject=issuer=CN=machineId、鍵0600で端末内のみ、backend 保存は公開証明書・期限のみ）だが、交渉は新規欠陥 F50（identity 形式のみ）で失敗。カーネル strongSwan は local.id 無しで CN=<machineId> を提示する一方 remote.id が裸 machine id（CN のみ証明書に無い FQDN identity）で peer config 不一致、kernel 同士でも AUTH_FAILED。両側 CN= 形式では ESTABLISHED・ESP ワイヤ確認で証明書・鍵・TS・ESP の健全性を証明。VPP 形は local が fqdn 裸 machineId、remote が修飾形で CERT ペイロード無しのため strongSwan 対向が信頼できず、VPP⇔VPP は未証明。F50 はコード修正済み（パッチ164）・実機再検証待ち：strongSwan remote.id は証明書モードで CN=<remote-device-id> 描画（local.id は描画なし維持、PSK 不変）、VPP は両 id ともトンネル修飾 fqdn（<machineId>-<tunnel>）で、F50 前の裸 local id が壊していた原典の鏡像形式を復元。SAN 判断：追加しない——原典 openssl 形式（-subj '/CN=<machineId>'、-addext 無し、fwikev2.py）を維持し、プロビジョニング済み証明書が30日ローテーション窓を待たずそのまま使え、VPP は id を完全一致で照合し subject でなく固定証明書ファイルで署名検証するため修飾 FQDN に SAN は不要。記録済み制限：kernel⇔VPP 証明書トンネルは依然交渉不可（CERT 無し修飾 FQDN 対 CN=<machineId> 期待、双方向）。この組み合わせに原典形式はなく、必要なら本人判断待ち。残る実機脚：単一VM netns 範囲の P6-13b kernel 交渉再検証、VPP⇔VPP 証明書交渉（多VM）、両端管理（ED-02a.5）での再配布完全証明。脚合格まで ED-02a.1 は部分合格のまま、親21件不変。AF-XDP 形式の同脚も第19弾で PARTIAL：local-key 初回投入と再設定、署名付き IKE_AUTH の対向到達、撤回クリーン（profile／SA／GRE 残留なし、remote 証明書除去）は実機証明済みで、strongSwan 対向との交渉は同じ F50 identity 形式で失敗し、VPP⇔VPP は未証明（多VM）。任意の `wanNatEnabled=false` 確認脚は第19弾では未実施（時間配分、合格条件外）。観測（欠陥番号なし）：プレーン切替直後の DIA 初回 apply が502 timeout×2（device did not respond in time）となったが interface／profile は実際には適用されており、再 apply で200。第18弾でも同型の初回 timeout 観測あり。F51（第19弾、2026-12-21）：F23 復旧手順自体は機能した——再作成 netdev への apply は何も適用せず名前付きで失敗し、VPP 再起動で XDP プログラムが再付着した——が、再起動直後の初回 apply が、死んだ旧 VPP インスタンスを指したままの保持 binary-API ソケットで `nat44_ed_plugin_enable_disable: Broken pipe`（HTTP 502）となり、新規接続になる2回目で成功して交通が復旧した。稼働中 agent の下の VPP 再起動は毎回 apply 1回分の失敗を伴う形。F51 はコード修正済み（パッチ165）・実機再検証待ち：接続系エラー（broken pipe、connection reset/aborted/refused、not connected、EOF）で失敗した call／dump／プラグイン存在プローブは接続を破棄し、新規 `sockclnt_create` ハンドシェイクとメッセージ表で1回だけ再接続して1回だけ再送する。存在プローブは保持した表を `control_ping` 往復で先に検証するため、再起動と共に配備されたプラグインが旧インスタンスの表で不在と読まれることもない。retval・プロトコル・タイムアウトエラーは再試行せず、再試行も失敗すれば両方の原因を伴って名前付きで表面化する。再送の安全性は収束設計による（計画全体の再 apply、F17 の望ましい状態到達済み retval 分類、置換型 setter、読み取り専用 dump／プローブ）。再起動の場合は新インスタンスが1回目を受け取っておらず、旧インスタンスで投入済みだったとしても新インスタンスの状態は新規のため、再送は重複ではなく必須。残る例外としてトランスポート文書に記録：再起動なしの接続断が create 型 call（`acl_add_replace` create、`classify_add_del_table`）の投入後に起きると、未付着オブジェクトが1個 VPP 内に孤児化し得る（呼び出し側は再試行の返却 index を記録）。同型監査：binary-API クライアントが agent 唯一の保持型デーモンソケットで、実ターゲット・fwabf トランスポート・品質モニタ・watchdog の各インスタンスがこれで回復する。FRR `vtysh`、zebra-rs／cradle（YAML 文書＋`vtyctl` 読み戻し、cradle への直接ソケットなし）、strongSwan `swanctl`、NetworkManager `nmcli`、`vppctl` CLI トランスポート、ホスト設定はいずれも呼び出し毎のサブプロセスでデーモン再起動で陳腐化せず、backend チャネルは既にバックオフ付き再接続を行う。検証は fake socksvr テストまで（陳腐化ソケットでの call／dump／プローブの初回回復、再試行ちょうど1回、両原因付き名前付き2回目失敗、retval／プロトコルエラーの非再試行、分類の正確性）。残る実機脚：稼働中 agent の下で VPP を再起動し（F23 復旧手順）、初回 apply 成功と交通復旧を確認すること。ここに合格記録はなく、親21件不変。第20弾（2026-12-22、単一VM netns範囲、パッチ170反映）判定どおり・格上げなし：P6-13b kernel は PASS（F50解消確認。描画 remote.id は CN=p6-peer-machine、両端 ESTABLISHED/INSTALLED、トンネル ping 双方向・iperf 約211/217 Mbit/s、ESP カウンタ増加、冪等再 apply で SA 維持、秘匿再確認、撤回クリーン。charon 内 conn 定義残留は ED-10 既知制限で新規欠陥ではない）。ED-02a.1 の単一VM残件は閉じたが、部分合格のまま（残りは VPP⇔VPP 証明書交渉と再配布完全証明＝多VM、kernel⇔VPP 証明書トンネルの制限も存続）。multilink AF-XDP 中核は FAIL（F52）：投入成立・matched/applied カウンタと label hits は priority/swap 順に動くが、操舵交通はどちらの WAN からも出ずブラックホール（ping 双方向100% loss、対向捕捉なし）、carrier-down failover も不成立（hits は断側 WAN に増え続けた）。素の DIA は正常で wanNatEnabled=false 逆向き到達もそこで確認、撤回で交通復旧。ED-02b.2／ML-01a は不合格。VPP 再起動脚は PARTIAL（F53）：F51 の broken pipe は再現せず初回 apply は再接続して CLI 実行まで到達（F51 機構の解消を実機確認）、パッチ159の dump 照合再投入は動作し watchdog restore は再起動から約52秒で収束したが、初回 apply 自体は F53 のインタフェース作成競合（lcp create unknown input）で502、交通も F52 で全断のまま。F52・F53・F54 はパッチ167〜169でコード修正済み・実機再検証は第21弾待ち（各発見事項の記録に統合、再主張なし）。閉じた親はなく、親21件不変。発見事項 F55（第21弾、2026-12-22）：VPP 再起動直後の初回 apply が10.7秒で HTTP 502 `device did not respond in time` になり2/2再現した。agent 側は F51 再接続・F53 preflight・dump 照合再投入が全て動作し watchdog restore が約38秒で収束して交通も戻ったが、backend の根拠のない固定10秒 job タイムアウトが先に切れ、configVersion が進まず収束した apply が失敗として記録された。パッチ171でコード修正済み・実機再検証は第22弾待ち（2026-12-23本人決定 (i)）：デバイスチャネルの待ちを明示分類し原典 configs.js 値へ復帰（job 系 `jobTimeout` 180秒、直接読み取り系 `directMessageTimeout` 15秒、パケットトレースは捕捉窓＋余裕を job 予算で頭打ち、証明書生成120秒とキュー配送試行30秒は従来どおり）。両キーは JSON オーバーレイ／環境変数 `JOB_TIMEOUT`・`DIRECT_MESSAGE_TIMEOUT` で設定可能（1秒未満は1秒へクランプ）。frontend/api-client は fetch タイムアウト無し。前段プロキシが先に切る可能性は原典構成でも同じ。分類・設定の単体テストで検証済み。合格記録はなく親21件不変。発見事項 F56（第22弾、2026-12-23）：VPP 再起動直後の初回 apply が36.0秒で HTTP 502・configVersion 不変となり、F44 linux-cp 読み戻し（静的経路 192.168.60.0/24、fd00:60::/64 が FRR 適用後も VPP FIB に無い）で失敗した。脚の時系列が候補競合を否定する：F53 preflight が待ちインタフェースは再起動約5秒後に出現し、route pre-flight は tap 経由で合格（tap アドレス／接続経路は FRR 適用前に既にカーネルに存在）、読み戻しは30秒予算を使い切り、watchdog restore は失敗した apply が transport を解放した後に開始して同秒に成功し、2回目 apply は200だった。apply／watchdog 競合も tap アドレス同期の欠落も無く、再起動直後の apply ではカーネル経路の linux-cp コピーが FRR 適用後30秒以内に起きなかった——再起動の混乱で linux_nl が経路イベントを取りこぼしたか、コピーが予算より遅いかはローカルでは区別できず（cap_net_admin／netns が無く linux-cp をプローブ不可）、どちらとも主張しない。証明された収束トリガーは FRR 設定の再投入（watchdog restore の full sync／2回目 apply、共に即時）。パッチ175でコード修正済み・実機再検証は第23弾再起動脚待ち：FIB 読み戻しが同一 apply 内で不足経路を再投入する——plan の FRR 行（IPv6 静的も同じ `ip route <prefix> ...` 形式）を収束予算の1/3と2/3時点で検証付き vtysh 経路により否定＋再追加、最大2回、各回名前付き記録——そのまま予算終了までポーリングを続ける。最初の時点は通常同期する経路が決して踏まない遅さ（高速経路不変：初回ポールで経路あれば vtysh 再投入も追加遅延もなし）で、2回目後も予算の1/3がコピー観測に残る。再投入失敗は記録してポーリング継続。予算終了時も不足なら同じ名前で失敗し再投入試行を明記（F44／F56）、ファイル記録は進まず、次 sync が従来どおり全設定を再投入する。同型監査：F53 インタフェース作成待ちは未適用で失敗し agent に VPP インタフェース生成トリガーは無いため名前付き失敗が正しく、F44 vtysh 不達は予算内リトライ済み、F47 MTU 読み戻しは同期 set＋read で非同期同期ホップ無し。単体テストで検証済み（再投入後にのみ経路が現れて apply 成功・再投入は不足経路のみ正確に、決して同期しなければ正確に2回再投入後に名前付き失敗、即時存在なら再投入呼び出しなし）。合格記録はなく親21件不変。carrier-down failover はパッチ172〜173でコード実装済み（2026-12-23本人決定 (a) ホスト carrier feed）：agent が multilink 適用中（選択順序を問わず、品質ゲートとは独立）に AF-XDP リンクのホスト netdev carrier を1秒毎に読みプラグインの新規 link-state verb へ投入し、データパスは新鮮な feed を hw link flag と AND する（5秒鮮度切れで flag のみへフォールバック）。DPDK は投入なし（flag 自体が carrier）、kernel／cradle は operstate 既読、af-packet ハイブリッドは carrier 実測待ち（ED-18a）。単体テストとピン留め VPP 27.02 注入プローブ（down 投入で hits 移動、鮮度切れフォールバック、clear 復旧、binary API 往復）で検証済み。実機 timed 脚 P6-09b は第22弾待ちで、ED-02b.2／ML-01a はこれで閉じず親21件不変。第21弾（2026-12-22、単一VM netns範囲、パッチ174反映）判定どおり・格上げなし：multilink AF-XDP 中核再検証 PASS（F52 実機解消確認。neighbor 未解決からの ml-on で再 apply なし、ping 双方向、priority/swap hits と対向捕捉 egress、iperf 約315/364 Mbit/s、ip4-arp resolved シグネチャなし、撤回・DIA 復旧クリーン。F54 削除拒否も PASS）。carrier-down は観測のみで failover 不成立（パッチ172〜173前、hits は断側に+17、up で即復旧）。VPP 再起動脚は F55 で PARTIAL（F51/F53 消滅、watchdog 約38秒収束・交通復旧、初回 apply は backend 固定10秒で502・2/2、configVersion 不進。パッチ171で修正済み・再検証第22弾待ち）。ED-02b.2／ML-01a 閉鎖は主張せず（carrier timed、品質／IPv6／override／load-balancing、kernel 脚が残る）、閉じた親はなく親21件不変。第22弾（2026-12-23、単一VM netns範囲、パッチ176反映）判定どおり・格上げなし：carrier timed 脚 P6-09b PASS（priority 成立後 `ping -D -i 0.2`＋長尺 iperf3 中に WAN-A carrier down、応答中断1.03秒・欠落4発、label hits は WAN-B へ移り WAN-A で凍結、逆向き ping 5/5、carrier up 約3秒で failback。パッチ172〜173のホスト carrier feed を実機確認）。VPP 再起動脚は新規 F56 で PARTIAL（F51/F53/F55 消滅を確認——初回 apply は36.0秒で名前付き応答——したが F44 linux-cp 読み戻しで502・configVersion 不変。watchdog restore と2回目 apply は即収束し交通復旧。F56 はパッチ175で修正済み・再検証第23弾待ち）。ED-02b.2／ML-01a 閉鎖は主張せず（品質再選択・IPv6・override・load-balancing と kernel 脚が第23弾に残る）、閉じた親はなく親21件不変。第23弾（2026-12-23、単一VM netns範囲）判定どおり・格上げなし：VPP 再起動直後初回 apply は PARTIAL で F56 継続（パッチ175の再投入2回が発火しても経路は VPP FIB に載らず35.8秒で502・configVersion 不変、後の apply は200で交通復旧。根本原因は linux-cp pair 存在前の lcp-sync 再投入と tap アドレス同期欠落と証明済み、パッチ177でコード修正済み・実機再検証は第24弾待ち）。AF-XDP 品質再選択 PASS（netem delay400 で約15秒で WAN-B へ、解除後約30秒で WAN-A へ復帰）、load-balancing PASS（iperf3 -P 8 で両 label に hits）、ポリシー毎 override PASS（絞った側だけ移動）。IPv6 multilink は新規 F57 で FAIL（policy6 matched 113,920／applied 0／fallback 113,920、素の routing のみ。原典に gateway6 は無く v6 next-hop の供給源は本人の設計判断、パッチ178は名指しのみで steering 追加なし）。kernel multilink 脚は新規 F58／F59 で FAIL（初回 apply が未存在 steering table で502、ECMP の table argv 位置不正。table 事前作成で priority／swap／品質は動作、carrier timed 未測定。パッチ179でコード修正済み・実機再検証待ち）。ED-02b.2／ML-01a と ED-02b.1 は閉じず、閉じた親はなく親21件不変。F57は2026-12-24に本人が選択肢A（任意フィールド gateway6 新設、golden masterを超える拡張）を決定し、第1段階（パッチ181〜182）で backend 保存・検証、api-client、syncgen の add-interface 境界への送出、frontend 入力を実装。第2段階（パッチ183〜185）で agent プレーンを実装：`gateway6` を持つラベル付き WAN は同じラベルで `{dev_id}#v6` の IPv6 リンクを描画し（AF-XDP／DPDK と ED-18a af-packet ハイブリッドでは VPP プラグイン link6／policy6——ハイブリッドの carrier feed は測定待ちで未配線のまま——、kernel では `ip -6` rule／table steering、cradle ではアドレス＋インタフェースでキー化した zebra-rs nexthop）、gateway6 インタフェース毎に派生 `::/0` default を描画して運用者の `::/0` 経路がそれを置換します。品質は family 毎に probe・feed され（link-local gateway6 はインタフェース scope 経由）、usable はリンク毎、carrier はインタフェース毎に1 feed のまま、パッチ178の注記はラベルの背後に v6 リンクが無い場合にのみ出ます。ピン留め VPP 27.02 でローカルプローブ済み（quality6／link6 の CLI・バイナリAPI）。実機再検証は第24弾の IPv6 steering 脚（policy6 applied で fallback でないこと、label6 hits、kernel `ip -6` 帯域、gateway6 撤回）で、合格は記録せず、第24弾（2026-12-24）では VPP 再起動直後初回 apply 脚が PASS（F56 実機解消確認、パッチ177：5.1秒で200、configVersion 773→774、保険不発、gateway6 なし形状）、kernel multilink＋carrier timed が PASS（欠落1発、0.42秒、failback。F58 の v4 未存在条件は未再現）、IPv6 steering は kernel PASS／AF-XDP FAIL（新規 F60：gateway6 保存時の全 apply が502、導出 `::/0` がホスト RA 既定経路に負けて VPP FIB に載らない）でした。F60 は2026-12-25に WAN デフォルト経路候補モデルでコード修正済みです（IPv4 原典互換・IPv6 同ポリシー、転送 FIB 内のみで metric 競合、ホスト管理経路は不奪取、carrier 除外と 2,000,000,000 ウォーターマーク、候補は OSPF／BGP へ再配布されず、DHCP／RA 取得はホスト所有、PPPoE 候補なし）。実機再検証は第25弾待ちで合格は記録せず、ED-02b.2／ML-01a と ED-02b.1 は開いたまま親21件不変。パッチ194（2026-12-25）は Phase 6 第25弾結果（2026-12-25、単一VM netns版：F60 WANデフォルト経路候補 全脚）を判定どおり、格上げなしで反映します。AF-XDP 静的候補中核は PASS（metric 順序／swap、同 metric ECMP、link-local gateway6、ホスト main 既定経路不変、F60 の502解消）、carrier／monitor／再起動／撤回は PARTIAL（新規 F61：overlay 変化が sync の Noop に吸収され再収束が走らず、VPP 系 carrier の読み先も tap だった。パッチ191で runtime 再収束経路を新設し carrier は物理 netdev 解決に修正、実機再検証は第26弾待ち）、kernel は PARTIAL（新規 F62：転送用 table 199 未存在時の読みが失敗し初回 apply が502。補足では table 事前作成後に交通成立。パッチ192で未存在読みを空扱いとし分類器を一元化。第26弾で未存在状態からの初回 apply を確認する——flush では table は消えないため再起動か明示消去が要る）、cradle は FAIL（新規 F63：ピン留め zebra-rs 26.12.1 が apt から消え 26.12.4 では読み戻しで全 apply 502。機構訂正：版差ではなく読み戻しコマンド形式の誤りで、vtysh 形式は両版とも brace 形式、native yaml 形式が正。両版実物プローブで一致確認。パッチ193で native YAML 読み戻し、error reply の名指し拒否、bgp redistribute kernel→connected（kernel 経路は再配布されない制限）、ピン 26.12.4＋直接 deb フォールバック＋hold に修正）、運用者／Tunnel／学習は PARTIAL（F64 候補：学習 gateway 取り込みが実効せず。ラボ注入失敗——RA 衝突と DHCP onlink 不足——と F61 に隠れた未検証であり製品修正なし。第26弾の再現形状とキャプチャ一覧はランブックに固定。Tunnel 非再帰は未実施）、プレーン切替は PARTIAL でした。ED-02b.1／b.2・ML-01a は閉じず、閉じた親はなく未決親21件不変です。第26弾（2026-12-25）は判定どおり格上げなし：F62 PASS、F61 kernel carrier／monitor PASS、F61 AF-XDP monitor PASS、cradle 描画・読み戻し PASS（F63）、RA 学習 PASS、Tunnel デフォルト PASS。AF-XDP carrier FAIL（F65、interface-map 橋渡し候補が tap へフォールバック。パッチ195で carrier feed 解決記録を共有）、cradle 交通 FAIL（F66、管理デフォルトに admin distance で敗北。cradle FIB 直接投入は所有権・preference・replay 契約が無くプローブで不採用、パッチ197で `fwd` 転送 VRF 化、show vrf 検証、observer の VRF table 読み、XDP detach。per-VRF OSPF／BGP 制限は注記。kernel VRF FIB と cradle eBPF 交通はローカル未証明）、DHCP 学習 FAIL（F67、取り込み・FIB 勝利も adjacency 未解決、DHCP が addr6 も抑制。パッチ196で IPv4 のみ抑制＋connected 被覆必須。実リース adjacency は未証明）、プレーン切替 PARTIAL。実機再検証は第27弾待ちで、ED-02b.1／b.2・ML-01a は閉じず未決親21件不変です。第27弾（2026-12-25）は判定どおり格上げなし：F65 AF-XDP carrier PASS（欠落1発・約0.41秒、failback）、F67 DHCP 学習 PASS（実リース、被覆なし保留、dhcp＋gateway6）、プレーン切替残留 PASS（直接 deb フォールバック未実施）。F66 cradle `fwd` VRF は PARTIAL（IPv4 全形状 PASS、iperf 約489 Mbit/s、管理デフォルト不変。IPv6 は新規 F68 で全形状0/5：cradle eBPF datapath に ND／multicast punt が無く、転送 FIB に `::/0` があると solicited-node multicast 宛 NS が WAN nexthop へ転送され冷状態 IPv6 が開始できない。VRF 特有ではなく cradle 一般で、zebra-rs 26.12.4／cradle-rs 1.1.10 に設定 knob なし。パッチ199で tc flower punt フィルタ（ff00::/8、224.0.0.0/4、broadcast）を実装したが、第28弾でこの形状では実効しないことが判明し上流 punt が本筋）。第28弾（2026-12-25）は判定どおり格上げなし：脚1 冷状態 ND 中核 FAIL（F68 継続、IPv4 PASS、管理デフォルト不変）、脚2 フィルタ順序・WAN 放出 FAIL（flower 描画済みだが冷状態 NS 12発で pref1 カウンタ不増、WAN 放出なし、NA なし）、脚3 非 VRF 対照・同型面と脚4 bridge SVI・再起動／プレーン切替後・撤回残留は停止条件で未実施（直接 deb フォールバックも未実施）。F68 順序切り分け：cradle TC は clsact filter ではなく tcx link attach（aya 0.14 が kernel >= 6.6 で tcx を自動選択）で、tcx ingress は clsact filter より前に走るため flower pref1 は順序上後ろで到達せず、一致条件の問題ではない。XDP は NS を PASS し、消費段は tcx `l3_forward_v6`。bpftool 実測は未取得で確定度は高だが未確定として開示し、第29弾冒頭の `bpftool net show` で確定する。代替案評価：自前 tcx prepend が本命だが eBPF 埋め込み・link ライフサイクルが要りローカル未証明のため今回実装しない。FIB `ff02::/16` LOCAL は契約未証明、AF_PACKET ND 応答は次善、nft／bridge／proxy ND／flower 条件変更は不成立、上流 punt が本筋。新規 F69：2回目以降の apply が全て502（tc teardown の ingress／clsact 名前不一致 `Invalid qdisc name: must match existing qdisc`、撤回・復旧含む）で撤回 apply 未成立の cleanup 留保が残った。パッチ201で修正済み（teardown は root・ingress・clsact を試行し、種類不一致は ingress／clsact 削除の正確な形状のみ冪等分類）、第29弾（2026-12-26、全脚）：脚1順序確定PASS（bpftool実測）、脚2 PARTIAL（F69再apply・撤回PASS、復旧は新規F70で502）、脚3冷状態ND FAIL（F68継続）、脚4 FAIL・未証明、直接deb未実施、br1残留、configVersion 985。F70はパッチ203でqdisc読み戻しゲートにより修正済み、パッチ204で空cradle形状はfwd VRFを描画しない。A tcx prependプローブは第30弾待ち（不成立ならBへ切替）。第30弾（2026-12-26、全脚実行。配備scp承認タイムアウトで一度停止後再開）は判定どおり格上げなし：脚1 F70 PARTIAL（Invalid handle解消・復旧apply2周全て200も撤回cand-offが新規F71で4回502）、kernel QoS同型面PASS（全apply200）、脚2 A tcx prepend PARTIAL中核成立（順序・冷状態ND・WAN放出なし・unicast退行なし実測。pin adopt不成立・SVI不成立で厳密条件未達、B切替不要）、脚3冷状態ND・同型面PARTIAL（全形状5/5、同型面成立、撤回502 F71、MLD未証明）、直接deb未実施、VM cleanup完了configVersion 1031・br1残留解消。F71は宣言とネスト参照の混同（trim一致検証がネスト参照でトップレベル宣言を満たし、routing_yamlがネスト参照を無条件描画）で、パッチ206で修正済み（共有述語が両半分を駆動、宣言組ゲート、merge／readback同型面にも適用。空形状はどちらも描画せず、routing単独形状は両方描画）。F72はzebra再起動で文書・VRF・tcxが揮発し再収束経路が無い件で、パッチ207でzebra watchdogを追加しengine経由full syncで復旧（単一適用者維持）。留保として再起動後running-config空は未実測で第31弾捕捉で確定します。F73はbridge addr6がadd-switch境界を渡らない件で、パッチ208でsyncgen→add-switch→cradle／VPP SVI描画まで運びます。kernel bridge未描画はparity残件として名指しnoteに残します。A本実装前提：predicate拡張（multicastのみではNA unicastが消費され、link-local宛＋NS／NAで冷状態全通）、bpffs pin一律EPERM（原因未確定、fd保持＋再起動時再attach要）、VLANローカル宛unicast設計判断、agentのAGPL-3.0-or-later配置と整合させるeBPF license判断、MLD未証明。第31弾（2026-12-26、全脚実行）は判定どおり格上げなし：脚1 F71 PASS、脚2 F72 PASS、脚3 F73 PARTIAL（SVI echo・bridge交通全て0/5で新規F74）、脚4 A前提PARTIAL、直接deb未実施、VM cleanup完了configVersion 1070。第32弾（2026-12-26、全脚実行）も判定どおり格上げなし：脚1 F74 PARTIAL（SVI echo IPv4／IPv6とも2周5/5でSVI部解消も、bridge transit双方向・iperf全て0/5、LANフレームがWAN経由L3転送でなく別bridgeメンバーへL2 flooding、LAN ARP／NSも同メンバーへ漏れ）、脚2 A冷状態ND PASS（gateway／client2／逆向きping6・IPv4双方向・WAN gateway全て5/5、WAN-B放出なし、iperf IPv4約373／IPv6約395 Mbit/s sender SUM・単一VM veth、F68冷状態ND解消確認。F68脚のみでcradleプレーン全体・multilink合格ではない）、脚3同型面PARTIAL（ARP・ff02::1／::2応答、broadcast／DHCP／multicastのWAN放出なし、plain DIA全5/5、kernel QoS HTB・撤回後再apply・全5/5、RSはLAN捕捉まででRA応答未証明。broadcast ping・224.0.0.1応答なしは応答者不在で判定材料外）、脚4 MLD未証明（join／query窓でreport捕捉できず、脚5捕捉で遅延MLDv2 report 1件観測も捕捉窓不一致で製品欠陥と判定せずMLD成立でもない）、脚5 VLAN FAIL制限F75（tagged ARP／NSはpunt成立・応答も、taggedローカル宛unicast echoはpuntされずWAN-Aへ転送され0/5）、脚6再起動順序PASS（zebra-rs／agent両順序とも手動applyなし復旧、iperf約456／426 Mbit/s）、脚7撤回残留PASS（VRF・br1・punt／cradle tc・bpffs残留なし）。直接deb未実施、VM cleanup完了configVersion 1106。その後パッチ214でF74 transit修正をコード実装済みです：local_macs mapでSVI MAC宛のみpunt（SVI MACのみruntime収集、routed MAC除外）、VRRP仮想MAC transit未対応。第33弾（2026-12-26、全脚、判定どおり格上げなし）：脚1 F74 PARTIAL（transit中核は実機成立——SVI echo・client1⇔client2 transit IPv4／IPv6双方向全て5/5、撤回・再apply後も全5/5、iperf約338／296 Mbit/s、WAN-A L3転送でTTL／hlim減衰、パッチ214 datapath実効はtransit中核について証明済み——も、wan-b捕捉にLAN ARP request 1件・NS 1件のfloodがあり「LAN ARP／NS漏れなし」条件未達、新規欠陥番号なし）、脚2 MLD PARTIAL／未証明（広窓でもkernel生成report捕捉なし、crafted reportは補充のみ）、脚3 RA PARTIAL／未証明（RA daemon不在を前提記録、RSはLAN捕捉・RA応答なし・WAN放出なし）、脚4直接deb未実施（apt候補がピンと一致しフォールバック経路を通っていない、合格に含めない）、脚5 F75 VLAN制限記録のみ（再検証脚なし）。VM cleanup完了configVersion 1129。F74残件の機構：漏れコピーはpunt後kernel bridge floodingと判定（確定に近い。cradle XDPはplain bridge BUMをfloodせずピン留め逆アセンブルで確定、TC l2_switchへはpuntのTCX_PASSがtcx chainを終了させるため到達しない。ホスト発BUM非漏れ1件は反証候補として未説明で、機構直接証明キャプチャは第34弾に固定）。BUMを全メンバーへfloodするのはVPP bridge domain・cradle L2_MEMBERS・kernel bridge三面共通のswitch意味論であり、漏れなし条件はswitch意味論では原理的に満たせません。メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）。datapath変更は行っておらず推測修正も入れていません。検討した隔離案（target-aware punt＋kernel bridge port flood抑制の両方必須、片方のみでは成立しない）は不採用として記録し、同型面・リスクは不採用理由としてのみ残し、実装済みとは書きません。F74は閉じました。閉鎖監査（パッチ218、第34弾までの証拠、格上げなし・片方Passで親を閉じない）：ED-02b.1（kernel multilink）は閉じません（第24弾でpriority／swap・load-balancing ECMP・IPv6 steering・carrier timed PASS。ただしkernel品質再選択は全体FAILだった第23弾脚内でのみ動作し修正後の正式合格がなく、IPv4未存在steering table条件も第24弾で再現していません。残件は修正後kernel品質再選択脚）。ED-02b.2／ML-01a（AF-XDP multilink）は閉じません（中核第21弾・carrier timed第22弾・品質再選択／load-balancing／override第23弾PASS。ただしIPv6 multilink steeringはgateway6後の合格がなく（第24弾F60、第25弾静的候補中核はDIA既定候補の証拠でpolicy6 applied／label6 hitsではない）、tunnel-loopback交通とenforcement directionの正式脚もありません。ML-01はML-01b／cでも開いたまま）。ED-02g／ED-05（apt）とED-02h.4（Ansible cradle選択）は既存証拠では正式合格にしません（Ansible cradle収束の繰り返しと第34弾のapt候補＝ピン・導入済み・hold・直接deb skippingはあるが、P6-14のfresh／pre-zebra VMでのapt導入＋upgrade dry-run、P6-01dのchanged=0の2回目実行が記録にありません。残件は正式P6-14脚とP6-01d冪等キャプチャで、第35弾前提としてrunbookに固定。直接debは別物の未実施脚）。ED-02a.4／b.4も開いたまま（bridge／SVI／transit／ND／DIA証明済みだが、cradle話題一式とcradle multilinkは未実施で第35弾に固定）。閉じる親なし、未決親21件不変。F75は制限明記のみで修正未着手、保存VLAN deviceType deferredのままVLAN本実装時判断です。ED-02b.1／b.2・ML-01a・ED-02a.4／b.4閉鎖主張なし、閉じた親はなく未決親21件不変です。 第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。 第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。 第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。 第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。 第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。 第46弾（2027-01-01、KVMラボ、パッチ248〜249到達・触れたファイルのblob一致をorigin/main afa84f4で確認。KVMラボであり従来VM第45弾本体の代替ではなく、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残ります）は脚0〜5を判定どおり格上げなしで実施しました。脚0 LAN-NAT単独（peer返信経路assert入り）PASS、F91解消を実機確認（apply→再apply→撤回→再apply全て200、identity mappingとloopback rx FIB forwarding、ping両方向5/5（mapped宛inbound含む）、iperf outbound約1.67Gbit/s・inbound約2.22Gbit/s、変換egress捕捉、LAN-src漏れ0。wanNat=falseと重ならないmapped prefixでも成立し、撤回後残留なし）。脚1 LAN-NAT＋multilink FAIL（priority/swapともapply 200、変換egressと返信をpeerで捕捉したがping 0/5・iperf双方向不達、返信がdst LAN宛のままWANへ再egressしてループ。切り分けプローブでmultilinkポリシー単独（wanNat=false、LAN-NATなし）でも再現し、F91でもF88でもありません。F88はmultilink＋wanNat形状の別観測として分離）。脚2 nat1to1回帰・重なり形状PARTIAL（nat1to1 wanNat有効でinbound/outbound ping 5/5・iperf成立、撤回挙動も正常でF90 identity抑制は壊れていません。重なり形状ではnat1 inboundは成立する一方、nat1 inbound ACLのdeny-all tailがLAN-NAT返信を落とす併用意味論の残件で、番号付けしません）。脚3 QoS policing区別・EF PASS（EFマーキングtos 0xb8をワイヤで観測、逆方向iperf 9.78Mbit/s（設定10Mbps近傍）でviolateカウンタ増加、順方向約1.60Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、policer_input -2再発なし、撤回後残留なし）。脚4 cradleガードPASS（tunnel VXLAN／IKEv2形状ともF77／F78のfail-closed名指し拒否、configVersion不変、平文・LAN-src egressなし。他5形状も全て名指し502。別観測として番号付けせず記録：cradle DIA applyがdestination空表示のIPv6 static routeで502、未割当IF残留XDPは合格条件外で継続）。脚5 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL・mapped FIB残留なし、AF-XDP復帰、管理経路無事、最終configVersion 72、秘密混入なし）。脚1の機構はF92と番号付けしました（製品欠陥、コードと失敗プローブで機構確定：multilinkのIF inventoryにWAN分類を記録する経路が無く、classify_interfaceの呼び出しが存在せず、lcp create／multilink link行の既定で全WANがLANと分類されたため、lan-rxポリシーがWAN ingressにもattachされ、分類prefixに一致する返信がWANへ再steeringされました。kernel形式の無制限to-prefix ip ruleも同型で、cradleのstatic route形式は同型ではありません）。パッチ250でplanの型付き物理IF記録から分類し、kernel steering ruleをingress IF毎に制限します。実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。 |
| ED-04 | zebra-rs のライブ検証は静的経路のみ | 一文書適用＋読み戻しはパッチ39で実装済み（`system_config`＋`routing_yaml` を1文書に組み fsync+rename で stage、`vtyctl apply --filename`、`show running-config` 読み戻しでトップレベル行の存在を検証。フェイクによる単体検証済み）。残るのはライブ半分のみ: OSPF/BGP/prefix/policy と注記落ちするノブは実 zebra-rs で未読み戻し | ED-02f（VM で `--plane zebrars` の通し） ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-15 サブ項目（パッチ83、ED-02f 鏡像、証拠共有）：**ED-04a** zebra-rs+kernel、**ED-04b** zebra-rs+VPP+AF-XDP、**ED-04c** zebra-rs+VPP+DPDK、**ED-04d** zebra-rs+cradle。各々 OSPF/BGP/prefix・policy/注記落ちノブ一式のライブ読み戻し必須。従来 P6-15 はデータプレーン未指定で、kernel 単独実行で ED-04 を閉じられた。 |
| ED-05 | zebra-rs apt の通し未確認 | サンドボックスではプロキシ都合で apt 取得できず .deb 直取得で検証。playbook の keyring＋deb822＋pin の通しは実 VM 未実施 | VM で `edge_control_plane=zebrars` の Ansible 実行 ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-14 サブ項目（パッチ83、ED-02g 鏡像）：**ED-05a** zebra-rs パッケージの apt 通し、**ED-05b** cradle-rs パッケージの apt 通し。従来 cradle-rs は条件付きで、apt 未取得のまま ED-05 を閉じられた。 |
| ED-08 | cradle の verb 配線は完了（パッチ62）。multilink 操舵は実装済み（パッチ98）。第35弾（2026-12-27、cradle完成脚）は全脚実施しました：A2 IPv6 PASS、B1 multilink中核 PASS、B2 quality PASS、B3 carrier PASS、B5 ECMP PASS。A1 NAT／firewall FAIL（F76）、A4 LAN-NAT FAIL（F76）、A3 tunnel FAIL（F77）、A7 IKEv2 FAIL（F78）、A5 QoS FAIL（F79：HTB上限は実効、DSCPマーキングと逆向きpolicer区別なし）、A6 PARTIAL、B4 IPv6 multilink PARTIAL（priority脚はラボpeerアドレス喪失で未証明）、B6 tunnel egress blocked（前提A3 FAIL）、B7 PARTIAL／BGPはFAIL（F80：zebra-rs文書拒否）、B8 blocked。開示noteは全applyで不在でした（F81）。VM cleanup完了、configVersion 1270。閉鎖主張なし（ED-02a.4／b.4、ED-08、ED-02f.4、ED-04d、AG-09bはいずれも全脚合格ではありません）、未決親21件不変。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。 | パッチ62（2026-12-09）で verb ごとの形を設計 §12.4 に確定：`add-switch` は cradle ネイティブ（zebra 文書のブリッジドメイン、転送は eBPF。ブリッジデバイスとアドレスはホストコマンド）。経路 verb は構造上ネイティブ（zebra-rs の経路が tee で cradle に届く）。トンネル（none/psk）・ファイアウォール・LAN-NAT は §12.1 のカーネルハイブリッドのままで cradle 固有の開示注記付き。EVPN 拡張は描画しない（VNI や対向を運ぶ verb が無い）。multilink 操舵はパッチ98（2026-12-13、設計 §12.10）で sync エンジン所有の注入経路として実装：cradle 転送はカーネルポリシー経路を参照しないが zebra-rs の RIB を参照するため、選択を zebra-rs 静的経路として plan の `routing_yaml` へマージし、実ターゲットが単一の書き手で適用する。望ましい集合・ml-core 適格性・品質モニタ・陳腐化／フェイルセーフは kernel 形式と共用。常駐ループは選択変化時だけ導出文書を再適用し、sync 着地時は周期を飛ばす。fallback drop は nexthop キー `blackhole` 破棄形式（上流 `config-static.yang` で確認）。意味差は明記：load-balancing は ECMP、wan-rx は数えて注記、gateway 無しリンクは操舵不可（nexthop はアドレスでキー付け）、単一 FIB のため最長一致・同一プレフィックスは評価順の最初、運用者静的経路との衝突は名指し拒否、管理インタフェース出口は除外＋拒否（F5）。残るのは実機脚のみ：ピン留め zebra-rs 26.12.1 の文書受理（`interface:` リーフと `blackhole` キー含む）、出口がカーネルトンネルデバイス（eBPF ポートでない）の操舵経路を cradle がパントするか落とすか、品質再選択・キャリア断切替は未検証 第36弾（2026-12-27、F76〜F78橋渡しpuntプローブ。プローブ弾であり、手作業成立は方式証明までで製品合格ではありません）は全脚実施しました：脚0ガード・F81成立（masquerade単独は開示noteが実態一致でapply成功、firewall deny／LAN-NAT／tunnel／IKEv2はいずれもHTTP 502で形状名指し拒否、configVersion不変、部分適用なし、DIA維持）。F76は部分成立で橋渡し中核が成立しました（routed port宛IPv4をcradle_tcより前の手作業tcx puntでkernelへ渡すとmasqueradeとLAN-NATが双方向成立し、fragment／ICMP error、priority／swap steering、bridge回帰も成立、関係捕捉に平文・未変換egressなし）が、firewall denyは製品描画形では不成立でした：fwd VRF配下ではnftables forward hookのINが物理ingress名でなくfwdになるため、iifname描画の是正が必須です（F76副機構、新規番号なし）。load-balancingは分散しませんでした（kernel tableの単一nexthop、egressはWAN-B単独。未成立として開示）。punt併用でDSCPマーキングはワイヤに出ましたが（EF）逆向きpolicer区別は依然なく（F79残件）、HTB上限は実効のままでした。遷移漏れ窓の定量は未実施です（開示）。F77は不成立でした：tunnel decapはXDP段（cradle_xdp）で消費されTC puntに届かず、enslavement／静的neigh／port化／GREの各形とも交通不成立でした。F78は部分成立でした：charonをfwd VRFで起動するとSAが確立し再起動後も再確立しましたが、内側交通は不成立（F77依存）でpeer-origin initiateも未成立でした。fail-closedは保持され平文egressはありませんでした。新規欠陥なし。VM cleanup完了、configVersion 1388、全インタフェース未割当、AF-XDP復帰、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していません。同時進行の本実装（別担当）ではF76 punt拡張A（routed port宛IPv4をreflexion_puntでkernelへpuntし、nftables forward／input／classifyのiifnameをfwd VRF下でも効く形へ是正）を製品コードへ入れますが、ガード解除は本実装＋再検証合格後で、本パッチ群では解除しません。tunnel／IKEv2ガードは維持します。F77／F78はDプローブ（routed portのeBPF無効化）か制限正式化かの次段判断として残し、ここでは決めません。 第37弾（2026-12-27、F76 punt再検証。ガード一時解除は検証ビルドのみで、製品ビルドのガードは維持）は全脚実施しました：脚0ガードPASS（deny outbound／inbound、port-forward、LAN-NAT、tunnel none、IKEv2 PSKはいずれもHTTP 502で形状名指し拒否、configVersion不変、DIA維持）。脚1 masquerade PASS。脚2 punt直接証明PASS（tcx順序reflexion_punt→cradle_tc、routed_macs、run_cnt増加）。脚3 QoS PASS（HTB上限実効、DSCP EFがワイヤ到達。逆向きpolicer区別が出現しましたが記録のみで、F79の格上げはしません）。脚4 steeringはラボ形状補充後にPASS（priority／swap）、load-balancingは単一egressのみで開示残件です。脚5 bridge PASS。脚6遷移・再起動PASS。脚7遷移漏れ窓は漏れありで合格主張なし（合計1,044件、10クラスタ、各約0.19〜0.24秒、全件未変換、定常時denyは実効、機構未確定）。脚8a deny PASS、8b LAN-NAT 1:1 PASS、8c inbound deny-all PASS、8d port-forward FAIL（新規F82）、8e deny＋LAN-NAT併用PASS。F82は、backend syncgenが`classification.destination.ipProtoPort`の中身を`destination`直下へ平坦化する一方、agentは`destination.ipProtoPort.interface`を読むため、保存形状のport-forward（および同型のnat1to1）が全プレーンで常にapply失敗する欠陥です。パッチ225で修正済み、実機再検証待ちで、合格主張はしません。VM cleanup完了、configVersion 1482、全インタフェース未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除しません（deny／LAN-NAT／tunnel／IKEv2維持）。遷移漏れ窓の機構切り分けとガード解除判断は次段です。 | ED-02b.4 の実機実行（ED-08a/b のクローズ証拠も兼ねる）。サブ項目（パッチ83）：**ED-08a** cradle の IPv4 multilink 操舵（実装済み、実機脚 ED-02b.4）、**ED-08b** IPv6 操舵（同じ注入形式で実装済み、実機脚 ED-02b.4）。両方とも品質・フェイルオーバ挙動必須で、コードだけでは閉じない。 第38弾（2026-12-28）でF82は3プレーンとも実機解消し、遷移漏れ窓の機構はnft再構築と確定（パッチ227で原子投入へ修正、再定量待ち）、AF-XDP ACL撤回のF83はパッチ228で修正（再検証待ち）。edgeAccess他WAN素通しは意味論判断待ちで、ガードは解除しておらず未決親21件不変。 | 第39弾（2026-12-28、漏れ窓再定量、AF-XDP ACL撤回、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；脚1漏れ窓再定量PASS（deny対象UDP 500pps＋masquerade 500pps、再構築12 applyで未変換漏れ0件、masq捕捉39,924件全件変換済み、LAN送信元0、nftサンプラ4,512件でテーブル不在0——パッチ227が実機で漏れ窓を閉じた）；脚2 AF-XDP ACL撤回は撤回PASS（port-forward／nat1to1／edgeAccessとも撤回apply全て200、ACL残留なし、撤回後交通拒否——F83実機解消。edgeAccess他WAN到達607 Mbit/sは同型の意味論観測として記録し判定に混ぜていない）、outbound policy全撤回も200・残留なしだがdeny執行自体が不成立のため脚全体はPARTIAL（新規F85）；脚3回帰PARTIAL（cradle検証ビルドのdeny／LAN-NAT／port-forward／nat1to1とkernel port-forward／nat1to1はPASSで未変換egressなし。bridgeは未割当状態から入る遷移でmember L2 v4・transit v4がブラックホール（新規F84）、multilink steering＋wanNatEnabled併用ではLAN送信元のまま未変換egressし応答が配送されず不成立（新規F86、wanNat offでは成立））；脚4 multilink rules→空遷移プローブはクリーン（apply 200、ml ACL残留なし、ping回復）。F84：cradle bridgeへWAN-B未割当（link DOWN）状態から入るとbridge memberにcradle_tc/cradle_egress/XDPが付着しmember L2 v4・transit v4がブラックホールになった（ARP解決、v6/SVI成立、apply 200）。割当状態から入ると成立し、zebra-rs再起動＋applyで回復——収束が遷移履歴依存。パッチ231で修正済み（bridge memberはebpf無効を明示描画）、実機再検証待ち。F85：VPP系outbound deny ACLが生成されるがLANへ適用されずdeny対象iperfが489 Mbit/sで成立した（fw-default-allowの後続適用がインタフェースのinput ACLリストを置換）。パッチ230で修正済み（インタフェース毎単一チェーンACL、inboundも同型）、実機再検証待ち。F86：AF-XDP multilink steering＋wanNatEnabled併用でsteered egressがLAN送信元のまま未変換で出て応答が配送されず不成立だった（apply 200、開示noteなし。steeredパケットがDPO impositionでNAT44 in2outより前にfeature arcを離れるため）。パッチ232で修正済み（NAT44 output-feature変換＋fwabf arc順序固定）、実機再検証待ち。ガード解除の材料は揃った（漏れ窓0件、F83実機解消、cradle検証ビルドでdeny/LAN-NAT/port-forward/nat1to1の定常執行と撤回が成立し未変換egressなし）が、ガードは解除していない：ガード解除とedgeAccess他WAN意味論は本人判断でここでは決めず、F84をその束に含めるかも同じ判断に含む。tunnel/IKEv2ガードは維持する。VM cleanup完了、configVersion 1775、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。 | 第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
| ED-09 | SRv6：cradle プレーンは先送り解除（パッチ62）。linux-cp seg6 境界のガードとプレーン排他を実装（パッチ100）。残るは実機脚と verb レベルの要件 | パッチ62で縮小：cradle の制御プレーン（zebra-rs）は SRv6 ネイティブ（ロケータ、EVPN over SRv6）で、§12.4 の配線も同じモデルの上にあるため、「SRv6 は使わない」という全体の先送りは cradle プレーンには適用しない。ただし verb から SRv6 構成を描画する箇所は全プレーンで無い（verb 集合にロケータ／SID／VNI のフィールドが無い）。パッチ100（2026-12-13）でコード半分を閉じた：(1) ピン留め VPP の linux-nl プラグインに seg6 処理が無いことをピン留めビルドで確認（encap getter は MPLS のみ）し、zebra-rs の seg6 encap 経路は linux-cp 変換を通らない上流境界と確定。agent は VPP＋zebra-rs の apply 毎にカーネル FIB を検査し、変換できない `encap seg6` プレフィックスを名指し警告する（管理出口は除外、apply 自体は成功）。encap 無し nexthop オブジェクト経路は実機検証のまま。(2) プレーン排他を強制：agent の単一データプレーン選択に加え、Edge Ansible がプレーン切替を収束させる（非 VPP 選択で既存 VPP と vfio バインドを停止・無効化、制御プレーンはもう一方を停止・無効化）。残り：(1)(2) の実機検証（ED-09a/b）と、verb レベルで SRv6 を要求する将来の要件への設計（ED-09c） | VPP プレーンで SRv6 を使う要件、または verb レベルの SRv6 要件 サブ項目（パッチ83）：**ED-09a** zebra-rs nexthop/seg6 経路の linux-cp 変換生存をライブ検証（AF-XDP/DPDK 接続方式の分割は N/A。変換は VPP への制御経路で両方式共通。実行した接続方式は記録）、**ED-09b** cradle tee と linux-cp の相互排他を強制・検証、**ED-09c** verb レベル SRv6 設計（要件発生時）。どれも他を閉じない。 |
| ED-14 | FRR ライブ検証の不足 | サンドボックスでは権限不足で FRR デーモンを起動できず、生成設定のライブ投入＋読み戻しは未記録（`vtysh -C` の構文受理まで） | VM の FRR へ生成済み OSPF＋静的設定を投入し読み戻す ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-11 サブ項目（パッチ83、ED-02d 鏡像）：**ED-14a** FRR ライブ＋カーネル FIB、**ED-14b** FRR+VPP+AF-XDP（linux-cp）、**ED-14c** FRR+VPP+DPDK（linux-cp）。FRR+cradle は N/A（zebra-rs 必須）。単一 VM 版のカーネル FIB 単独合格は ED-14a のみ。 G1/G2/G3（パッチ150、ED-02d 参照）：インタフェース OSPF 描画・BGP send-community・LAN NAT route-map 骨格の修正はコード完了・テスト検証済み。ED-14a/b の実機再検証は第17弾待ちで、このパッチで脚が合格することはありません。 F46（パッチ151、ED-02d 参照）：WAN アドレスへのローカル制御配送の修正（identity mapping＋reflexion-local-control プラグインノード）はコード完了・ピン留め VPP プローブ検証済み。ED-14b の実機再検証は第17弾（P6-11b）待ちで、このパッチで脚が合格することはありません。 第16弾（2026-12-20、単一VM netns範囲、パッチ152反映）：ED-14a（P6-11a kernel）はPARTIAL（custom経由でFull/Established・交換・verb・収束成立、G1 IF-OSPF描画なし・再配布対向可視性未証明・G2両プレーン確認）、ED-14b（P6-11b AF-XDP）はFAIL F46（WAN宛制御ユニキャストがNAT44 out2in/ip4-localで落ちる）、P6-11dはPARTIAL（生成名保持・G3受理）。G1/G2/G3はパッチ150、F46はパッチ151でコード修正済み、実機再検証は第17弾待ち。ED-14の脚は合格せず、コード修正で判定は格上げしない。 第17弾（2026-12-20、単一VM netns範囲、パッチ155反映）：ED-14a（P6-11a kernel）はPASS（IF-OSPFのみ・G1確認、Full/DR・Established・交換、`sendCommunity`両形式・G2確認、再配布対向可視性は補完脚で証明しgateway対向自身形状の留保付き、verb・収束・冪等・撤回成立）、ED-14b（P6-11b AF-XDP）はFAIL F47/F48（F46部品確認・OpenSent/Exchangeまで進展も、tap MTU 9000でDBD拒否、OPENはbgpdにもtapにも到達せずNAT44 TTL 1 time-exceededがプローブ証明済みで記録のtcpdump帰属は誤り）、P6-11dはPARTIAL（骨格・生成名保持・G3確認、ACL本体不在NO_MATCH）、P6-16aはPARTIAL（無交通応答分離も`[]`でない）。F47＋ACL＋空リストはパッチ153、F48はパッチ154でコード修正済み、実機再検証は第18弾待ち。ED-14は開いたまま（14b FAIL、14c未実施）、閉じた親なし、親21件不変。 第18弾（2026-12-20夜、単一VM netns範囲、パッチ156反映）：ED-14b（P6-11b AF-XDP）はPARTIAL（F47/F48修正を実機確認：VPP IF/tap MTU 1500が保存値と手動修正なしで一致、OSPF Full/DR、BGP Established、ttl-1 divertedカウンタ増加・ip4-icmp-error不変、カーネル＋VPP FIB経路、順方向client ping／iperf 529 Mbit/s、冪等・撤回・DIA復旧。逆向き開始pingのみ100% lossでNAT44 out2in `no translation`が機構確定、通常のNAT意味論かBGP広告LANとの不整合かは本人判断事項で欠陥番号なし。本人決定2026-12-21（パッチ157、ED-02d.2参照）で逆向き開始はN/A・条件を順方向交通＋広告・収束に狭め、ED-14bは単一VM netns範囲で合格）、P6-11d（ED-02e）はPASS（ACL `deny any`本体をrunning-config保持、新規NO_MATCH journalなし）、P6-16a（AG-09a.1）は第18弾判定PARTIAL、F49プローブ2026-12-21でVPP AF-XDP入力捕捉挙動・verb欠陥でないと証明しpingレート受入でAG-09a.1合格（AG-09参照）。ED-14は開いたまま（14bは2026-12-21決定で合格、14c未実施）、閉じた親なし、親21件不変。 F47（パッチ153、ED-02d 参照）：保存 MTU 伝播の修正（VPP 描画・tap 明示設定・両側読み戻し・撤回復元）、再配布 ACL の deny-any 本体（P6-11d）、空トレースの空リスト化（P6-16a）はコード完了・テスト検証済み。第18弾で実機確認済みです（P6-11b MTU読み戻し・OSPF Full、P6-11d PASS、P6-16a無交通`[]`。P6-11b/16aは他条件でPARTIALのまま）。F48 はパッチ154で別途コード修正済みです。 F48（パッチ154、ED-02d 参照）：TTL 1 ローカル制御振り分け（NAT44 out2in の裁定前 TTL チェックが対向 BGP OPEN を殺していた）はコード完了・ピン留め VPP プローブ検証済み。第18弾で実機確認済みです（P6-11b BGP Established、ttl-1 divertedカウンタ増加、ip4-icmp-error不変。脚は逆向き開始pingの判断事項でPARTIALのまま）。 |
| ED-18 | カーネル tc ホップ経由の VPP+DPDK 送出スケジューリング（変種a設計済み・パッチ97、実装手順1–5着地・パッチ101–105、実機検証待ち） | 本人指示（2026-12-13）で具体配置に先行して設計を実施: `docs/edge/phase5/ed18-wan-af-packet-tc-design.ja.md`（英語版 `.md`）。同日に実装 go-ahead があり、手順1（プレーン同一性＋Ansible）はパッチ101、手順2（名前解決＋事前検査）はパッチ102、手順3（QoS HTB 描画）はパッチ103、手順4（撤回＋ウォッチドッグ）はパッチ104、手順5（文書／ランブック）はパッチ105で着地。実機脚は残る。変種の確認（2026-12-08）: AF-XDP 送信はカーネル qdisc を迂回するため WAN=AF-XDP だけでは tc は効かない。(a) WAN を af-packet にし送信を dev_queue_xmit 経由にする（本命、今回設計）、(b) AF-XDP 受信専用＋tap 送出＋tc HTB（フォールバック、未設計）。設計要旨: LAN は DPDK 維持、列挙 WAN はカーネル所有 af-packet（Ansible 作成、`qdisc-bypass-disable` 必須——バイパス有効は黙った無操作で、ピン留め VPP で確認済み）、linux-cp 不変、HTB ツリーはパッチ60写像を物理 netdev に描画しパッチ47の DSCP マークでキーイング、inbound ポリシングは VPP 維持、tc／適用失敗は硬い失敗（本変種に注記で数える未スケジュール結果は無い）、管理インタフェース絶対除外。選択表面は第5の DataPlane 値 `vpp-dpdk-afpacket-wan`＋`edge_af_packet_wan_interfaces`（パッチ101で着地）。判断点 D1–D9 は2026-12-13に本人が決着（記録は設計 §9 末尾）: D1–D3 と D5–D8 は推奨通り、**D4 は推奨に反して性能優先——tso/gso/gro は有効のまま GSO 会計歪みを受容**（明示変数 `edge_af_packet_wan_offloads`、ドライバ既定に委ねない）、D9 は a.5 計測脚へ先送り。手順1では Ansible 拒否（§4.3 項目1–3・6）、ホスト準備（共有 MTU 変数、物理 netdev に IP 無し、明示オフロード）、起動後に各 af-packet インタフェース存在と qdisc バイパス無効を検証、列挙 WAN デバイスの vfio 除外、teardown（HTB qdisc 除去プレースホルダ、作成 exec とホスト準備の除去、暗黙復元なし）も着地。手順2（パッチ102）では `af_packet_dump` 名前解決連鎖、agent unit へのリスト配線、適用時事前検査（照合、§4.3 項目4–5、管理除外、af-packet 存在、`show hardware-interfaces` 詳細による qdisc バイパス証明——ピン留めバイナリが実装しない手順1の `show host-interface` 前提を訂正——、`tc` 可用性）が着地し、全て部分適用前に名指しで拒否する。手順3（パッチ103）で描画が着地: af-packet WAN インタフェースに束縛されたポリシーはパッチ60の HTB ツリーを物理 netdev に描画し（pedit 断言なし、tc ingress なし）、そのスケジューリング行は適用されて数えて落とされず、他所に束縛された行は数えて開示する従来通り。事前検査はプランの tc 行を部分適用前に判定し、§3.8 確認で無マーク（DSCP 0）と判明した品質モニタのプローブは発信時に CS6 をマークするようになった（ポリシー書き換えの留保と VPP egress マークでの生存は ED-18a.3 実機項目。トンネル形式毎の外側ヘッダマーキングも同様で、伝播しないことが判明している形式は無いため注記はまだ数えない）。手順4（パッチ104）で撤回とウォッチドッグを正式化: 再構築管理 HTB 収束（旧・新プラン撤去と再構築、本変種へ入る／離れる full 適用での列挙 netdev 収束、管理インタフェースを決して撤去対象にしないこと、部分再構築失敗時の前ツリー復元）、Ansible プレーン切替時の HTB 除去とハイブリッド限定の vfio WAN 除外（旧 WAN デバイス再列挙で束縛復元）、ウォッチドッグの名指し `af-packet-unverified` エラー状態——保存プランの af-packet インタフェース無しに、またはバイパス有効／未証明で戻る VPP は部分復元を試みず、復帰時に事前検査がバイパスを再検証してから復元する。性能数値は主張せず、設計 §8（ED-18a.5）で計測を定義。代償: WAN ポートが DPDK 高速経路を外れ上限はカーネル経路級、CPU 追加、Ansible／ウォッチドッグの管理ホップ追加、トンネル粒度は DSCP キーイングの範囲。実機脚は Phase 6 の実機／VM 時間待ち（ランブック P6-22a–e、パッチ105で作成）。D9 は a.5 計測待ち | VPP プレーンで送出スケジューリングが必須になる配置（§11.8 再検討条件）。サブ項目（パッチ83）——**代替であり両方必須ではない**：**ED-18a** WAN af-packet＋tc HTB を設計で細分: **a.1** 設計記録（完了、パッチ97、トラフィック主張なし）、**a.2** 実装の単体／描画証拠（4手順中手順1–4全てがパッチ101–104で着地、文書／ランブック手順5はパッチ105——enum／parse、Ansible 構文／描画／拒否 fixture、dump 解析、事前検査拒否 fixture、HTB 変換 golden fixture と注記数 assert、撤回／ウォッチドッグ収束と名指しエラー fixture。実装証拠は完了するが、a.2 合格はまだ記録しない——記録するのはランブック P6-22b 監査）、**a.3** 実トラフィック下のライブシェーピング（P6-22c: HTB クラスカウンタでスケジューリングとバイパス無効、realtime limit%、借用、デフォルトクラス、トンネル形式毎の外側ヘッダマーキングを証明）、**a.4** 撤回／永続化（P6-22d: ポリシー除去、プレーン切替、再起動、ウォッチドッグ。管理に触れない）、**a.5** 対象級ハードウェアでの性能計測（P6-22e。VM 数値は不合格で、D9 受容基準／判定枠は計測時に本人向けに残す）。**ED-18b** AF-XDP 受信専用＋tap 送出＋tc HTB（フォールバック）。ED-18 は一方が設計・実装・実トラフィック検証され、**かつ**他方が本人決定で置換済み／N/A と記録された時に閉じる。a.1 単独では何も閉じない |

## Multilink

| ID | 項目 | 現状と理由 | 解除条件 |
|---|---|---|---|
| ML-01 | プラグインの実トラフィック検証 | 制御面・CLI・バイナリ API・full sync／noop／撤回は実 VPP で確認済みだが、転送・強制方向・トンネル loopback のトラフィック・品質再選択・キャリアダウン切替は未合格（第20弾でカウンタ／hits の増加は観測したが交通はブラックホール、F52） | ED-02 の VM 構成（2リンク＋トラフィック源） ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-08/P6-09。単一 VM netns 版（ランブック第12節）は両リンクと対向を既存 VM 内に用意し、品質再選択脚を `tc netem` で blocked 解除する（劣化 VM 不要）。転送／カウンタ／フェイルオーバ／品質は vpp-af-xdp プレーンで ML-01a を合格させられるが、ML-01 自体は ML-01b（DPDK）と ML-01c（両端管理）合格まで開いたままで、性能は ML-04／ハードウェアに残る サブ項目（パッチ83）：**ML-01a** VPP+AF-XDP プラグイン実トラフィック、**ML-01b** VPP+DPDK、**ML-01c** 両端管理の方向独立性（登録済み2エッジ、複数 VM 必須。接続方式は記録し、この脚はプラグインのポリシー機構の話なので一方で足りる）。a/b 各々転送・カウンタ・強制・トンネル loopback・キャリア断・品質再選択・IPv6・ポリシー毎オーバーライド・負荷分散一式必須。kernel multilink は ML-01 ではなく ED-02b.1、cradle 操舵は ED-02b.4（ED-08）。従来文言では単一 VM 版 veth 上 vpp-af-xdp 単独で ML-01 を閉じられたが、規則下では ML-01a（ML-01c を除く）合格に留まり、ML-01b/c 合格まで ML-01 は開いたまま。  パッチ159（2026-12-21 本人決定、選択肢 (i)）：F19 監査の重大度高項目——VPP 再起動後の空 fwabf プラグインに対して収束が成功を返す件——は dump 照合再投入として実装済み（設計 `docs/edge/phase5/phase5-multilink-dump-reconcile.ja.md`、同種監査による品質モニタ定期再送含む）。第20弾（2026-12-22）で AF-XDP 中核脚は FAIL（F52：カウンタ／label hits は priority/swap 順に動くが操舵交通はどちらの WAN からも出ず、carrier-down failover も不成立。素 DIA 正常、撤回で復旧）。dump 照合再投入は同弾の再起動脚で動作したが（dump 不一致を記録し無効化・全再投入、watchdog restore 約52秒で収束）、脚自体は PARTIAL（初回 apply は F53 競合で502、交通は F52 で全断）。F52・F53 はパッチ167／168でコード修正済み・実機再検証は第21弾待ちで、ML-01／ML-01a の合格主張は無く、件数は親21件で不変。 |
| ML-04 | 単一 Mutex の簡略化 | 設計の worker 別シャードではなく、フレーム毎に1回の単一 Mutex。マルチコアのスループット影響は未測定 | ML-01 の性能結果で競合が見えたら ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-10（ML-01中の観測）。単一 VM netns 版（第12節）の数値では本項目は閉じない：veth/CPU の律速が Mutex より先に来る サブ項目（パッチ83）：**ML-04a** VPP+DPDK でのスループット/Mutex 計測（閉じる／存続を決められる唯一の項目）。VPP+AF-XDP は **N/A（理由：Mutex は両接続方式共通のプラグインフレーム経路にあり、DPDK レートでの上限が低天井の AF-XDP 形式を律する。競合が見えてシャード化した場合の再計測も ML-04a）**。kernel/cradle は N/A（プラグイン無し）。単一 VM 版数値では何も合格しない。 |
| ML-06 | CLI トランスポートの制限 | この VPP ビルドには ACL 作成と統計リセットの CLI がなく、CLI 経路は精密なエラーを返す。完全なのはバイナリ API 経路のみ。本人決定（2026-12-11）: 制限として記録して閉じる案も提示されたが、見える制限として開いたままにすることを選択。VPP ビルドに該当 CLI が生えるか本人が再検討するまで、選択により未決のまま | VPP ビルド側に CLI が生える以外はなし（見える化済み） サブ項目（パッチ83）：**ML-06a** ACL 作成 CLI の出現＋CLI トランスポートでの使用、**ML-06b** 統計リセット CLI 同様。一方の出現は他方への縮小。親は両方揃うか、本人が残りについて開いたまま決定を再検討した時に閉じる。 |

## 運用・デプロイ

| ID | 項目 | 現状と理由 | 解除条件 |
|---|---|---|---|
| OP-01 | reflexion 自体のデプロイ未決 | 本番の置き場所（無料ドメイン／無料 VPS 等）は未決で、「デプロイは最後に考える」が本人決定 | Phase 6 の後に本人が決定 サブ項目（パッチ83）：なし。ホスティング選択肢は代替であり必須変種ではない。本人の配備決定＋選択形態の稼働で閉じる。 |
| OP-03 | aikonlee Ansible の実ホスト通し | 参照環境側: setup-26.04.yml はコンテナのパッケージ層まで、teardown.yml は構文のみ。setup-24.04 は実地済み | 実ホスト／新規 VM で各1回（参照環境のため優先度低） ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-20手順2 サブ項目（パッチ83）：**OP-03a** aikonlee `setup-26.04.yml` 実地通し、**OP-03b** `teardown.yml` 実地（setup-24.04 は実地済みでサブ項目ではない）。一方の合格は他方を閉じない。管理 Ansible 初回実地は別残件（BE-05 付録、P6-20a）で、どちらも合格させない。 |
| OP-04 | Edge teardown の実地未記録 | Edge Ansible は setup の初回実地（2026-12-05）までで、teardown の実行記録がない（要確認） | Phase 6 後に VM で teardown を実行 ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-21 サブ項目（パッチ83）：**OP-04a** DPDK バインド済み導入後の teardown（NIC アンバインド。P6-21 の従来形式）、**OP-04b** 非 DPDK 導入（kernel/AF-XDP/cradle）後の teardown。一形式の記録は他形式を証明しない。 |
| OP-05 | VPP は master daily の pin | 27.02-rc0 の daily を pin＋hold 中。27.02 正式後は fdio/2702 への切替と再 pin が必要。プラグインのツリー内ビルドも 27.02 専用 | fdio/2702 に 27.02 が出たら サブ項目（パッチ83）：**OP-05a** `fdio/2702` 切替＋再 pin＋Edge Ansible 収束、**OP-05b** multilink プラグインの正式 27.02 ビルド＋ロード、**OP-05c** LAN-NAT プラグイン同様。リポジトリ切替単独や一方のプラグインでは閉じない。 |
| OP-07 | インストール媒体・イメージなし（ダウンロード配布はパッチ77で実装） | ISO インストーラと仮想アプライアンス（VMware/KVM/VirtualBox）はない。ダウンロード配布は完了：`vX.Y.Z` タグで管理（backend＋frontend バンドル）とエッジ（agent）の tarball を SHA256SUMS＋ビルド来歴アテステーション付きで GitHub Release に公開し、既存の手動／Ansible 導入経路へ入る。残るのは媒体／イメージ（構築ツールとハイパーバイザ検証が必要）。リリースワークフロー自体は GitHub 上で未実行 | イメージ構築スライス＋検証用ハイパーバイザ。別途、本人の初回タグまたは dispatch ドライランでワークフローを実証 サブ項目（パッチ83）：**OP-07a** リリースワークフローの GitHub 実証（初回タグか dispatch。未了の間、配布半分はローカル検証のみ）、**OP-07b** ISO インストーラ（導入して検証）、**OP-07c** VirtualBox アプライアンス（起動検証）、**OP-07d** KVM 同様、**OP-07e** VMware 同様、**OP-07f**（パッチ87、CI 半分はパッチ96で実装）リリースワークフロー自身による reflexion VPP プラグインのビルド（ワークフローはピン留め .deb 一式を取得し（`scripts/fetch-pinned-vpp.sh`、ピンは Edge Ansible から読み、sha256 照合、インストールせず抽出）両プラグインをランナーでビルドするようになり、tarball は宣言付き skip を運ばなくなった。残るのは実地半分、OP-07a と共有の初回 GitHub 実行での実証）。ハイパーバイザ形式を外すのは互換マトリクスの主張縮小を伴う本人決定 N/A のみ。ISO 単独や一形式の出荷は縮小であってクローズではない。 |
| OP-08 | ベアメタル経路は提供済み・検証待ち（パッチ78で縮小） | `edge_target: baremetal` opt-in＋管理インタフェース保護チェック＋導入ガイド（ユーザーガイド2.3節）は完了。実機（実 NIC と DPDK PMD、IOMMU、hugepages、インストーラ、シリアル）での通しは未実施 | コンソールのある実機1台での通し（ED-02 と大半共有） サブ項目（パッチ83）：**OP-08a** 実機でのインストーラ＋シリアル＋管理インタフェース保護、**OP-08b** 物理 NIC の DPDK PMD/IOMMU/hugepages（ED-02c.2 鏡像）、**OP-08c** 非 DPDK プレーン（kernel か AF-XDP）でのベアメタル通し。VM 形状の合格や DPDK ベアメタル単独では閉じない。 |
| OP-09 | ホスト OS アップグレードなし。agent 自己アップグレードは実装済み・初回実地待ち（パッチ79で縮小） | `version`＋`sha256` 付きスケジュールが原典の `upgrade-device-sw` ジョブをキューし、チェックサムは認証済みチャネル経由（信頼の錨、reflexion 拡張）。予定時刻＋ジッタで取得、不一致・強制なしダウングレード拒否、版数レイアウト差し替え、launcher が再接続でヘルスゲートしクラッシュ／タイムアウトで自動ロールバック。監査は `upgrade.json`・ローカル UI・統計応答・デバイス文書。互換ウィンドウ文書化済み（同じ `0.MINOR` は自由、移行中は1マイナー違いまで）。残るのはホスト OS アップグレード（`upgrade-linux-sw` は明示拒否）と、初回実デバイスアップグレード＋強制ロールバック訓練（検証はフェイクリリースサーバと launcher フィクスチャまで） | Phase 6 で実地アップグレード＋訓練。ホスト OS 分は別途設計 ランブック：[phase6-validation-runbook.ja.md](phase6-validation-runbook.ja.md) P6-19 サブ項目（パッチ83）：**OP-09a.1** 初回ライブ agent アップグレード、**OP-09a.2** チェックサム不一致拒否、**OP-09a.3** 強制ロールバック訓練、**OP-09a.4** 強制なしダウングレード拒否、**OP-09b** ホスト OS アップグレード設計・実装。P6-19 は a.1〜a.4 のみで、合格しても OP-09 は OP-09b に縮小するだけで閉じない。 |

## 解決済み（再掲しないための付録）

古い記述で「未決・未検証」と出てくるが、後の節で閉じたもの:
認証の実挙動（ログイン経路、Refresh-JWT、APIKEY 単独は401）、
aikonlee 版のベース化、登録バリデーションと captcha の前倒し、
`numberSites` への改名、DB の方式決定と SQLite 同梱、Phase 1b/1c、
Phase 2/2.5、Phase 3 の全範囲（155操作・実時間読み取り8操作・SMTP・
PostgreSQL 実地）、Frontend↔Rust Backend の合格確認、
Agent↔Node のライブ相互接続、zlib+base64 圧縮、増分 verb の収束、
VPP 版数の確定、FRR→VPP 伝達の確定（linux-cp）、制御／データプレーン
選択式、カーネル系変換、multilink D1〜D5、ライセンス配置、
agent ローカル Web UI（パッチ17/18）、fwagent CLI パリティ（パッチ19）、
Edge Ansible の初回実地で見つけたバグ2件（パッチ15/16）。
2026-12-06 にさらに3件を解決: PP-01（golden master 由来の AGPL 判断は
本人の決定で現姿勢を維持し、Backend/Frontend/api-client は Apache-2.0 の
まま。LICENSING.md に決定として明記）、PP-03（ドキュメントの陳腐化は
パッチ22で更新。internal-design §4 の UI 認証記述は既に現行で変更なし）、
PP-06（脆弱性報告は非公開で受ける決定。SECURITY.md を追加し、
GitHub の非公開脆弱性報告／Security Advisories への誘導とした）、
PP-05（参照資産は参照する必要がないため
wontfix でクローズ）、PP-08（動画教材は不要としてクローズ。代わりに
ドキュメント用スクリーンショットの整備を PP-09 として新規追加）。
同日さらに BE-02（api-client の対象範囲）を解決: パッチ26 で
golden master の全155操作に型付きメソッドが揃った（150操作を追加。
自由形式のボディは `serde_json::Value` のまま untyped-by-spec と
明記）。操作ごとのチェックリストと、途中で見つかった golden master と
Rust バックエンドの食い違いの全リストは `docs/api-client-coverage.md`。
食い違い自体はバックエンド側の近似として BE-04／BE-07 側の話だった。
また BE-02 の作業中に見つかった `backend/tests/agent_e2e.rs` の
コンパイル不能（パッチ19の `client::run` 5引数化への未追随）は
パッチ27 で修正済み（`stop_flag` には `None` を渡し、バックエンドの
テスト全27件が通過）。
同日さらに BE-04（Phase 3 の近似群7件）を解決: パッチ29 で
fork の実ソースに合わせて全件を実装した。(a) policy `/meta` は
導入台数つきの実データを返す。(b) appstore は fork と同じく
`applicationsUrl` のリモートフィードを起動時＋1時間毎に取り込む
（fork にローカルシードは存在しない）。(c) members options は
実データから計算（account／見える organization／その group 集合、
`{id, value}` 形式）。(d) VRRP status は fork のグループ形状で、
デバイス別 status は統計ポーリングの保存生データから取る。
(e) logs filter はカタログ識別子をインストール済みアプリ引き当てで
解決する（未導入は 404）。(f) LTE reset は fork と同じくキュー投入
（ジョブ記録＋200応答、接続時にチャネル配送。オフライン投入→
接続で完了を e2e で確認）。(g) `mailerService` は nodemailer の
既知プリセットを解決する（host/port 設定時は無視、認証情報は
user/password 両方ある場合のみ、という fork の挙動まで再現）。
詳細な対応表は英語版の付録を参照。
同日さらに BE-06（Backend の TLS）を解決: パッチ31 で、本人が選んだ
fork と同じ方式 — バックエンドプロセス自身が TLS を終端する
ネイティブ TLS（axum-server + rustls、システム OpenSSL なし）を
実装した。同じルータを `httpsPort`（3443）で提供するのでデバイス
チャネルは WSS になり、Frontend/agent の既定値
`https://localhost:3443` がそのまま正しくなった。設定キーは fork の
`httpsCert` / `httpsCertKey`（環境変数 `HTTPS_CERT` /
`HTTPS_CERT_KEY`）。fork のベンダパス既定値は採用せず、未設定＝
未構成（平文のみ、ログに明記）、設定済みだが壊れている（片方だけ
含む）はファイル名を挙げて起動エラー、正常なら HTTPS 有効、という
三態にした。リダイレクトも fork を再現: `shouldRedirectHttps`
（基本既定 true）の間 HTTP リスナは
`https://<ホスト>:<redirectHttpsPort>`（既定 3443）へ `307` で
応答し、`/.well-known/acme-challenge` だけ免除。false なら
fork の production プロファイルと同じく両リスナで提供する。
rustls のサーバ設定は crypto provider を `ring` に明示固定した
（依存グラフには provider が2つ入り、プロセス既定の近道は成功
パスで panic するため）。検証は `backend/tests/tls.rs`
（HTTPS 提供、リダイレクト on/off、fixture CA に対する実検証つきの
デバイス登録＋WSS チャネルの通し）と `tls` 単体テスト
（起動三態）、加えてバイナリの3モード実走確認。
同日さらに BE-07（155操作との突合監査）を解決: パッチ30 で
機械的テスト `backend/tests/route_audit.rs` を新設し、両成果物を
パースして (method, path) 集合を突合した（再実行は backend crate で
`cargo test --test route_audit`）。結果: golden master の155操作
（100パス）は全てメソッド込みで一致し、不足ルートはゼロ。
Backend 側は157操作（102パス）で、差分は意図的な agent 向け
デバイス面の2件のみ — `POST /api/connect/register`（デバイス登録）と
`GET /{machine_id}`（デバイス WebSocket チャネル）。golden master が
由来とするユーザ API には含まれない面であり、テスト側で
許可リスト化したため、今後のずれは両方向ともテストで落ちる。
旧記載の「非 golden ルート4件」という見積もりは、この2件に確定した。
記録は `docs/backend-route-audit.md`。
同日さらに AG-02（`REFLEXION_AGENT_STATE` 未読）を解決: パッチ33 で
状態ディレクトリの解決順を `--state-dir` → 環境変数
`REFLEXION_AGENT_STATE`（空は未設定扱い）→
`/var/lib/reflexion-agent` とし、ユニットが export する変数を
agent が実際に読むようにした。`StateDirectory` を改名しても
黙ってずれることはなくなる。解決順の単体テストを
`edge/agent/src/main.rs` に追加し、ユーザガイド §3／§5.2
（日英）を更新した。
同日さらに FE-03（デスクトップビルドのローカル検証）を解決:
パッチ36 で CI の証跡により閉じた。Muse VM でのローカル確認は
今も不可能（GTK/WebKit 開発系が libzstd 競合で入らない）だが、
これは環境の性質であってコードの欠落ではない。検証は
`.github/workflows/frontend.yml` の `desktop` ジョブ
（Ubuntu ランナーで GTK/WebKit 開発ライブラリを入れ、
`cargo check --features desktop --all-targets`）が担い、
run #5（2026-12-04、head `66d8880`）で `gates`／`desktop`
両ジョブとも success。その head の `frontend/` ツリーは現在の
push 済み HEAD と同一であり、緑の確認は現在のコードに及ぶ。
範囲は `--features desktop` での lib／bin／テストの型チェック
までで、バイナリのリンク、アプリの実行、`dx` のデスクトップ
パッケージングは未検証のままであり、そう主張もしない。
同日さらに ED-06（apt-repo パッチの版数上げ確認）を解決:
パッチ34 で push 済みツリーを照合し、`ansible/edge/group_vars/
all.yml` の pin が zebra-rs 26.12.1／cradle-rs 1.1.10 で
あることを確認した。版数上げは最終ツリーに反映済みであり、
再上げは不要だった（生成時刻 22:03 のパッチファイル単体には
含まれていなかったが、実際に push されたツリーには入って
いた）。apt での実走確認そのものは ED-05 として残る。
同日さらに ML-05（PSK/IKEv2 輸送 loopback の誤分類）を解決:
パッチ35 で `edge/agent/src/multilink.rs` の `update_inventory` が
`vxlan_tunnel*` のブリッジ所属もトンネルブリッジの印として扱い、
三分類にした。`gre*` ブリッジの BVI はトンネル loopback、
`vxlan_tunnel*` ブリッジの BVI は `lcp create` 行があれば
トンネル loopback（ルーティング loopback と switch BVI は常に
Linux へミラーされる。暗号化なしモードのルーティング loopback
も同様）、なければ新設の `IfKind::PeerTunnel`（内部輸送
loopback は Linux ミラーなしで作られる）となり、`attach_set`
には決して含まれない。BVI 分類は無条件に再計算されるため、
輸送 loopback を switch BVI と記録した永続状態は次回の収束で
自己修復する。現在輸送 loopback に attach されているポリシーは
修正後の初回収束で detach されるが、それが意図した是正である
（原典の peer-tunnel 除外に一致）。ダウングレード時の注意:
`PeerTunnel` バリアントの追加により、それを含む状態ファイルを
旧バイナリは読めない。設計文書 §2.3 も更新し、単体テスト
（PSK 形状の棚卸し、陳腐化状態の修復、暗号化なしモード）と
PSK／IKEv2 フィクスチャによる変換の通しテストでカバーした。
同日さらに AG-01（登録ペイロードの実検出）を解決: パッチ37 で
登録がホストの実インタフェース一覧を送るようになった。
`sysinfo::InterfaceInfo` に devId を追加し、正規化済み sysfs
パスから純粋関数 `dev_id_from_sysfs_path` で導出する（PCI は
ファンクションを16進2桁へゼロ埋め — `0000:00:08.0` →
`pci:0000:00:08.00` —、USB チェーン、PCI 親に対する名前
ベースの VLAN 形式 `vlan.<tag>.<親 devId>`。USB 親と仮想
インタフェースは devId なしで、原典のスキップ規則に一致）。
`client::registration_interfaces` がペイロードを構築する:
loopback と devId なしを除外し、devId で重複を除き、
ドライバ／MAC／MTU／リンク／IPv4／IPv6 を報告し、
`deviceType` は `vlan` か `dpdk`、ゲートウェイとメトリックは
送らない（そのためバックエンドは全インタフェースを LAN と
分類する — 既知の制約）。`ip_list` は残ったインタフェースの
重複しない IPv4 アドレス（最大4件、なければ IPv6、それも
なければ `127.0.0.1`）。一覧の水増しはせず、使える
インタフェースが1つなら1つで登録する。使えるものがゼロの
ホストだけがプレースホルダの組へフォールバックし、stderr に
警告を出す。ロードシミュレータは明示的な入口
（`register_simulated`、空の棚卸し、警告なし）で従来通り
プレースホルダの組で登録し、ワイヤペイロードは不変。
`get-device-info`／`get-device-stats` も呼び出し毎に再検出
して同じ実インタフェースを報告する（フォールバック時は
プレースホルダの組）。バックエンドがチャネル報告と登録内容を
突き合わせるための是正である。内部設計 §4 とユーザガイド
§3（日英）を更新。サンドボックスの agent_e2e はフォール
バック経路を通る（このホストは `lo` と仮想インタフェース
のみ）。
同日さらに ED-01（汎用実 PlanTarget の不在）を解決: パッチ39 で
`edge/agent/src/realtarget.rs` に汎用実ターゲットを実装し、
コード完成＋単体検証済みとした。全セクションに2つの seam
（プロセス実行の `CommandRunner`、VPP バイナリ API の
`VppApiOps`）越しの実行器が入った: host_commands はカーネル系で
最初に argv 実行（File exists は成功扱い。差分は機械的な逆操作化
＋nft テーブル `ip reflexion` の flush-and-rebuild）、vpp_cli は
vppctl で1行ずつ（出力のエラーマーカーで判定）、vpp_api は型付き
操作へディスパッチ（ACL 系は fwabf の符号化を汎用化して実装。
`multilink ...` 行と `acl ml-*` は合成した MultilinkTarget が所有し
タグ接頭辞の境界を単体テストで固定。不正な行は黙って落とさず
エラー）、frr_config は stage＋`vtysh -f -C` 検証（デーモンに触れる
前に中断）→`-c` 列の一括投入→成功後のみ `write`（差分の撤回は
`negate_frr` による機械的な否定化）、zebra-rs は ED-04 の一文書
適用＋読み戻し、host_config は設定可能なシンク（既定
`/etc/dhcp/dhcpd.conf`）へ fsync+rename で書き単体が存在する
場合のみ reload、FileTarget の保存は最後（物理適用が全て成功
した時だけ記録が進む）。差分は状態を持つセクションを結果プラン
へ収束させ、失敗時は名前帳とターゲット所有ファイルを復元する
（multilink 部品は自身を snapshot 復元）。配線は
`SyncEngine::with_options_and_target`（旧 `with_target` の
プレーン固定は両コンストラクタの再基底化で是正）、
`--target file|real`（既定 file、不正値はエラー）、デーモンは
Applier を先に作り適用済み状態から MultilinkState を復元して
ApiTransport 上の MultilinkTarget を合成する。simulate は
FileTarget のまま。Edge Ansible の agent ユニットは
`--target real` を渡す。テストはフェイク先行（実行器ごとの
argv 列の固定、zebra の組立と読み戻しの一致／不一致、
host_config のシンク／復元／空での切り捨て、host_commands の
逆操作化と nft 再構築、vpp_api のゴールデン行、名前解決の
優先順位、エンジン水準の full／noop（ランナ呼び出しゼロ）／
smart／ロールバック／全失敗（failed:true の永続化））。
実 VM での実地実行は ED-02 に残る — 実 VPP／FRR／zebra-rs に
対しては一切実行していない。
同日さらに ED-12（実 `sw_interface_dump` 名前解決は multilink
経路のみ）を解決: ただし前提の是正つき。multilink 経路は
dump による dev_id 解決をしていなかった — `MultilinkTarget` の
`interface_names` は登録済み名の記録をプレースホルダに重ねる
だけで、実 `sw_interface_dump` は fwabf トランスポート側
（multilink の名前→index 解決用）にあった。パッチ39で汎用化
したのはそのトランスポートの dump を実ターゲットの解決連鎖へ
組み込んだこと: プレースホルダ＜永続化した NameBook 記録
（dev_id⇔名前、名前→index。状態ディレクトリの
`name-book.json` に保存し、agent が登録したインタフェースと
dump の一致から蓄積）＜`VppApiOps` 経由の実
`sw_interface_dump`（カーネル系では実施しない。呼び出し毎に
1回。トレイトが infallible のため dump の失敗は記録／
プレースホルダへ黙ってフォールバック）。優先順位と失敗時
フォールバックは単体検証済み。
同日さらに ML-07（品質値の供給源＝モニタがない）を解決:
パッチ40 で生成側を `edge/agent/src/monitor.rs` に実装した。
原典の `fwwan_monitor.py`／`fwtunnel_stats.py` を実測して
モデル化: 1秒 tick・リンク毎に ICMP echo 1発、タイムアウト
1000ms、原典の外部 `fping` の代わりに raw ソケットで
自前実装（新規依存は `socket2` のみ）。損失はスライディング
ウィンドウ（トンネル30／WAN 20 サンプル、損失＝ウィンドウ
失敗率、開始時は空＝原典のトンネル側に統一）、RTT は
除数16の EWMA（初回サンプルで種付け）。供給はバイナリ API
越しに変化時のみ（Δloss ≥ 1pt または ΔRTT ≥ 30ms）＋
リンクの初回サイクルは必ず供給（未プローブのインタフェースは
ml-core からは品質完全＝全て0に見え、未供給のリンクが品質
選択を黙って勝ち続けるため）。対象は永続化された
`MultilinkState.links` から（トンネルは next_hop＝ピア
loopback、WAN は next_hop＝ゲートウェイ宛て。`0.0.0.0` や
解釈不能な next_hop は対象外）、モニタは `link-quality`
グループを持つポリシーが適用済みの間だけ動く（原典の
品質ルール数ゲート）。フィーダは自前の `ApiTransport`
（2本目のバイナリ API 接続）を持ち、永続化された適用済み
状態を tick 毎に読み直す専用スレッドで動く（チャネルループ
内では同期 IO をしない）。起動は `--target real` の VPP
デーモン経路のみ（カーネル／cradle では no-op、FileTarget と
simulate には付かない）。意図的な差異2件（multilink 設計
文書 §2.4 に明記）: (1) jitter は原典の定数0ではなく
RFC 3550 推定器で計算して実際に送る（定数0では要件表の
G.1010 jitter 上限が死んでいたため。供給トリガ自体は
loss／RTT のみで、jitter は相乗り）。(2) プローブ失敗時に
0ms を EWMA へ混ぜない（原典 WAN モニタの癖。トンネル側に
統一し、失敗は損失ウィンドウのドロップ点のみ）。
ml-core は純ロジックのまま。数学とスケジューリングは
FakeProbeTransport／FakeFeed で単体検証（17件）。
実地未検証（主張しない）: 実トンネルピアへの実プローブ、
実トラフィック下での品質再選択、フィーダの2本目のバイナリ
API 接続とターゲット側接続の共存、デュアル WAN の送信元
バインド（原典は `fping -I <dev>` でバインドするが本実装は
バインドしない）は ML-01／Phase 6 として本人の VM に残る。
ED-15 はリンクモニタ設定（変換 verb と WAN 監視設定）の
項目であり、本プローバはその品質供給の部分でしかないため
オープン継続。
同日さらに OP-02（Rust 管理側の Ansible がない）を解決:
パッチ41 で Edge ツリーの流儀に沿った `ansible/management/`
を新設した（setup／teardown、`reflexion` システムユーザ、
バイナリのコピーイン — `reflexion_backend_src`、空＝スキップ
という Edge と同じ型、全設定をモード 0600 の EnvironmentFile
へ描画しトークン秘密情報・DB URL・メールパスワードは
0644 のユニットに決して入れない — Edge UI ユニットの
ユニット内パスワードとは逆の分割、ネットワーク順序の
systemd ユニット。PostgreSQL のローカル導入ブランチを
使う場合はその後ろにも順序付け）。プレイブックは秘密情報が
未設定または `CHANGE_ME_IN_PRODUCTION` のままの場合と
`AGENT_BROKER_URL` 未設定の場合に assert で失敗する。
この assert により OP-06 の点検はこの導入経路については
閉じた（OP-06 自体はオープン継続 — 供給・ローテーションと
Ansible 以外の経路は手つかずで、項目文もその旨に縮小した）。
DB は既定 SQLite で `DATABASE_URL` に絶対パスを使う
（バックエンド自身の相対既定は systemd 下では CWD の罠）、
PostgreSQL は変数で切り替えるブランチ（ローカルサーバの
導入は任意）。実際にバックエンドが読む変数だけを配線した。
TLS は証明書と鍵の両方のソースが与えられた場合にだけ組を
配置し、バックエンドの all-or-nothing な起動契約に合わせた
（片方だけはバックエンドの起動と同じくプレイブックが失敗、
両方なし＝平文 HTTP のみ）。フロントエンドの dist は配置
できる（`reflexion_frontend_dist_src`）が、バックエンドは
静的ファイルを配信しない — 配信には運用者自身の静的サーバと
`CORS_WHITELIST` が必要であることをプレイブックの README と
ユーザガイド §1.2 に明記した。検証水準（正直に記載）:
両プレイブックの `--syntax-check`、両テンプレートの
sqlite／postgres × TLS あり／なしでの行単位の描画確認、
配布ファクトを 26.04 に偽装した localhost 実行での
assert 経路の確認まで — 実地実行はまだない。実ホストでの
初回実行（管理側が手作業で立っている本人の VM）は未実施で、
OP-04 の先例と同じ姿勢である。
同日さらに FE-04（Frontend が共有 api-client を使っていない）を解決:
パッチ42 で Frontend は crate を消費する側になった。
`frontend/Cargo.toml` が `reflexion-api-client` に依存し、
自前のクライアントとモデルは削除した（`frontend/src/api.rs`
655行、`frontend/src/models.rs` 697行。疎結合ドキュメント用の
表示ヘルパー `doc_str`/`doc_title`/`doc_id`/`mask_secret` は
`app.rs` のプライベート関数へ移し、サマリのカウンタは crate の
無型サマリ節から読む）。全画面を crate の型付きメソッドと
リクエスト構造体へ配線し直した（ログイン／アカウント検証を含む。
デバイス承認は `isApproved` 付きの `update_device`、静的経路の
作成はセッションの組織を `org` クエリに渡す型付きリクエスト、
通知の解決は `resolve: true` の `update_notification`、サマリは
`get_organization_summary` 経由）。疎結合な画面はこのために
crate へ追加した `get_value`/`list_values`/`delete_value`
ヘルパーを使う。crate 側の前提変更は2件: `danger_accept_invalid_certs`
を wasm32 では cfg で外した（旧 Frontend クライアントと同じ型）、
`.github/workflows/api-client.yml` を新設して crate のゲートと
wasm32 チェックを回す（Frontend のワークフローも `api-client/**`
の変更で再実行される）。意図的な挙動変更が1件あり、これは改善である:
エラー文 — crate はバックエンドの `error`/`message` フィールドを
`ApiError::Http` へ抽出する（旧クライアントはレスポンスボディの
生文をそのまま出していた）。crate の golden master 形状に
強制された画面側の適応も2件: トンネル一覧は暗号化方式の代わりに
トンネル状態を表示する（crate の `Tunnel` モデルに当該フィールドが
ないため）、メンバー／トークン／アカウントの識別子は crate の
モデルでは任意のため旧モデルが必須としていた箇所は空文字へ
フォールバックする。`docs/architecture.md` §1（日英）は
「Frontend は crate を消費する」という記述に直した — ようやく
事実になった。検証: 両 crate のフルゲート（api-client 255件、
frontend 7件）に加え、両 crate の
`cargo check --target wasm32-unknown-unknown` をローカルで実施。
デスクトップ feature のチェックは CI の担当のまま（この VM では
GTK/WebKit の開発パッケージを入れられない — FE-03 参照）。
2026-12-07 に ED-13（VPP 再起動時の再投入ウォッチドッグ）を解決:
パッチ44 で `edge/agent/src/watchdog.rs` に実装。VPP API ソケットを
2秒毎に監視し（ソケットの無応答→復帰、または適用済みプランの
agent 生成インタフェースが dump から全て消えた＝空起動／見逃し
再起動の検知）、保存済みプランを共有 sync エンジン経由の全件 sync
で再投入する。ループ防止は1エピソード最大5回＋指数バックオフ、
尽きたら次の down→up まで失速。原典との意識的な差異: 原典は
プロセス監視＋VPP 自体の再起動まで担ったが、こちらではプロセス
監督は systemd の担当とし、ウォッチドッグは VPP を起動も停止も
しない（設計書 §2 に記録）。実 VPP 再起動に対する実地確認は
ED-02／Phase 6 に残る。
2026-12-07 に ED-03 の LAN-NAT 半分を解決: パッチ45 で自前 VPP
プラグイン `edge/vpp-plugin-lannat/`（AGPL-3.0-or-later）を新設し、
LAN NAT 1:1 を実装した（本人の決定: 上流 nat44 への近似写像でも
VPP 本体パッチでもなく、multilink と同じプラグイン方式）。ノード
`reflexion-lannat` は ip4-unicast アーク上で `acl-plugin-in-ip4-fa`
の後・`ip4-lookup` の前（原典の順序＝ファイアウォールの後、ルート
検索の前）に置き、共有 loopback の de-NAT は同じノードが loopback
の output マッチとして処理する。fork の符号化は再現していない:
上流の `acl_rule` にはアクション index を運ぶ `user_value` が無い
ため、（送信元, 宛先）プレフィックス対→アクションの対応は
プラグインが内部に保持し、マッチ判定もプラグイン内で行う。fork の
意味論はそのまま再現した（アクション配列は全体置換・全消去が削除、
ルール毎に forward／return の2アクション、return アクションの
アドレスは match 側・長さは action 側から取る原典の癖を含む）。
API は fork の2メッセージに倣った自前名前空間
`reflexion_lannat_action_add_del`／
`reflexion_lannat_attach_detach_match_acls` と読み戻し用 dump 対。
agent 側は `vppgen` の型付き符号化（バイトフィクスチャ）と
`realtarget` の `lan_nat_converge` seam（プランの src／dst 行を
ルールに組み、loopback 名は `169.254.0.1/32` の vpp_cli 行から解決、
収束はプラグインの dump を入力とする純粋関数で計画。lan-nat 行の
ないプランはプラグインを空へ収束させる＝削除経路）。証跡:
ピン版数ツリー両方（26.06／27.02）で警告なしビルド、抽出済み VPP
でのライブ smoke 13項目（ロード、API 登録、変換層の例ポリシーの
投入、dump 読み戻しのバイト一致、show CLI、detach＋全消去での
空への収束。27.02 では `show features` でアーク順序を実測）。
agent のフルゲート（fmt／clippy／テスト 216＋4件／cargo doc）も
通過。パケット変換の実トラフィック検証は ED-02／Phase 6 に残る。
ED-03 は QoS の判断のみで未決のまま。
2026-12-08 に ED-03 残件の調査と対処方針を記録: パッチ46 で
設計書に §11.8 を新設した。IKEv2 の fork 専用3設定はピン版数
そのものの上流ソース（FDio/vpp commit
`84d995637c1db026c7095730933af8dbe27263f2`）で裏取りし、結論は
3件でバラバラだった: (1) replay-check は喪失していない — 上流は
IKE の子 SA に常時アンチリプレイを付け（ikev2.c:2665）、既定の
窓は 64（ipsec_sa.c:900-904）。原典の窓 448 は 2 の冪でなく表現
できず、設定手段は CLI のみ（バイナリ API には無い）。
(2) IKE SA 寿命は上流に概念自体が無い（プロファイルの寿命は
子 SA 用のみ。再鍵は相手主導）。(3) PFS は ESP 変換集合に DH
フィールドが無いため主導は構造的に不可（ikev2.c:5282, 4674）
だが、相手が提案すれば応答側で成立する（ikev2.c:260-264,
1605, 1645）。従来の「3件とも上流既定に落ちる」というまとめと、
agent の警告文言（「プロファイルはそれ無しで適用される」
「PFS は起きない」と読める表現）は事実と異なるため、警告文言
だけは本パッチで修正した（挙動は不変。agent フルゲート通過）。
QoS は内訳を確定した: 分類・DSCP 書き換え・inbound ポリシングは
ピン版数ツリーの上流プリミティブ（classify＋qos／policer API）で
再現可能で、再現できないのは outbound の HQoS 階層スケジューリング
のみ（上流に egress スケジューラ自体が無い）。代替（ポリサ上限化、
DSCP を下流へ、tc HTB は ED-07）と HQoS 再移植の見送り理由も
§11.8 に記録。推奨対処は、IKEv2＝現行の警告付き受理を維持し
replay 窓だけ CLI 行で追随、QoS＝プラン全体を失敗させる現行
エラーから「分類＋マーキング＋ポリシングへ縮退し、落ちた行を
数えて注記する」形へ移すこと。どちらも挙動変更を伴うため
本人の確認待ちとし、本パッチでは挙動を変えていない。構造的な
代替として WireGuard（ピン版数ツリーに上流プラグイン同梱、
3件とも設定概念ごと消える。ただし reflexion 同士のトンネルのみ）
と Kernel プレーン＋strongSwan（ED-10、3件とも設定可能）も
§11.8 に位置づけを記録した。ED-03 の残件は方針確認のみ。
2026-12-08 に ED-03 を解決: 本人が §11.8 の両推奨を確認し、
パッチ47 で QoS の縮退適用を、パッチ48 で replay 窓の CLI 行を
実装した。パッチ47: QoS プランは全体失敗から縮退適用へ移行。
変換層が add-interface の `bandwidthMbps.rx` から inbound 帯域
（rx-kbps、無ければ原典既定の 100 Mbps を注記付きで使用）を
導出し、実ターゲットが `VppApiOps::qos_converge` の seam で
分類（egress map）・DSCP マーキング・inbound ポリシングを
記録ベースで収束させる（削除は空への収束）。適用できない行
（outbound スケジューリングパラメータと分類ポリサ attach＝
fork の `classifier_acls_set_interface_policer` は上流に同名義の
受け口が無く、上流の `policer_classify_set_interface` は分類
テーブル index の設定）は理由付きで数えて変換注記に開示する。
パッチ48: 変換層が vpp_cli 行
`set ikev2 profile <name> anti-replay-window 512`（512 は原典の
448 の直近の 2 の冪、プラン注記でも開示）を出し、実ターゲットが
その行だけをバイナリ API によるプロファイル作成の後に回して
実行する。同じプランで削除されるプロファイルには実行せず、
プランから消えたプロファイルには行自体が無いため、削除経路が
消えたプロファイルへ窓を設定することはない。残存制限（受理済み、
再発見防止のため記録）: (1) VPP プレーンでは outbound 階層
スケジューリング不可（上流 VPP に egress スケジューラ自体が
無い。HQoS は上流 20.01 以降に削除済み。ポリサは上限化のみで
スケジューリングではない）。非 VPP+DPDK プレーン向けの指定
等価物は ED-07 の tc HTB（2026-12-08 本人決定）。(2) IKE SA
寿命は上流に概念が無く再鍵タイミングは相手主導（警告付き受理を
維持）。(3) PFS は ESP 変換集合に DH フィールドが無く主導・
強制は不可だが相手主導では成立する（警告付き受理を維持）。
実 VPP での実地実行は ED-02 に残る。
2026-12-08 に BE-03（生成 OpenAPI の CI diff）を解決: パッチ49 で、
Backend が utoipa で自らの OpenAPI を生成するようになった
（`backend/src/openapi.rs`。コミット済み成果物 `backend/openapi.json`、
再生成は `cargo run --bin gen-openapi -- openapi.json`）。
`backend/tests/openapi_diff.rs` が CI（`.github/workflows/backend.yml`）
で golden master と diff する: オペレーション集合は golden master
（155操作、意図的なデバイス側 extra 2件は許可リスト）と `app.rs` の
リテラルなルータ（157操作・102パス）の両方と一致しなければならず、
注釈付き表面についてはスキーマ形状と成功ステータスも一致しなければ
ならない。注釈は Rust 型がある場所では精密（認証ハンドラ、
`resources.rs` の型付き作成／選択ボディ、デバイス登録、固定形状
レスポンスの DTO）で、それ以外は正直に自由形式（ドキュメント・
コレクションはスキーマレス JSON をやり取りするため生成スキーマは
空で、パスとメソッドだけを比較する。汎用 CRUD 機構の精度は
偽らない）。初回 diff の仕分けでは明確な Backend バグは出なかった
（仕様に合わせて曲げたものはない）。乖離10件は
`backend/openapi-deviations.yaml` に deliberate として記録
（必須性を型でなくバリデーションコードで強制するもの — 登録、
選択ボディ2件、ログイン／公開設定のレスポンス、golden master が
ボディを宣言していないレスポンス — 登録、検証、既出の
api-client-coverage の不一致 — 組織作成、トークン作成、組織サマリ）。
1件は UNDECIDED として本人の判断待ち: POST /api/members のリクエスト
形状（fork の招待フィールド userRole / userPermissionTo が Backend の
縮小した CreateMemberBody では黙って落ちる。golden-master-decisions.md
にも記載）。記録のない乖離と古くなった記録はどちらも diff で落ちる。
その UNDECIDED はパッチ50（2026-12-08）で本人の決定に従い実装で解消
した: POST /api/members は fork の招待ペイロードを採用し、userRole の
写像と各フィールドの扱いは golden-master-decisions.md に記録した。
members に残る乖離は、生成スキーマが追加で宣言する従来フィールド
role / group の deliberate 記録のみ。
2026-12-08 に PP-02（Phase 0 の実物確認2件）を解決: パッチ51 で、
本人の回答を記録して閉じた。(a) 原典 flexiEdge 実機のベース
Ubuntu 版数は、実機での発見タスクではなく要件として決着した
— reflexion は Ubuntu 26.04 をサポートし、それは VM 経路で
実装・確認済みであるため、実機での版数発見は不要。(b) 本人の
過去の flexiEdge 試行はデバイス接続まで至っていない（未実施）
ことが、本人の確認で確定した。
2026-12-08 に PP-04（golden master の整形候補）を解決: パッチ52 で、
表現の衛生のみを整形した（各変更は fork の実ソースで裏取り。
全記録は golden-master-decisions.md の PP-04 節）。(1) `GET /version`
に `operationId: versionGET` を追加し、全155操作が operationId を
持つようになった。(2) YAML 汚染 enum（6箇所・10値。Phase 1b の
「9件」は spike 側の数え方）は golden master 自身の生成過程の
産物だった: `reference/build-golden-master.py` の PyYAML（YAML 1.1）
ラウンドトリップで fork 仕様書の無引用 `yes`/`no`/`on`/`off` が
真偽値化したもの。fork のモデル／サービスに合わせて引用符付き
文字列へ復元した（`Interface.dhcp`／`internetAccess` は yes/no、
`DeviceSyncStatus.autoSync` は on/off、dhcp 削除の `force`
パラメータは yes/no）。`DeviceResponseStatus` は null を enum から
除いた（fork は `error` に `'timeout'` か null を返し、null は
`nullable: true` が既に許容するため許容集合は不変）。
`PeerCryptoAlg` の null は文字列として実在の値だった: fork の
`models/peers.js` の `cryptoAlgsValues` に文字列 `'null'`（ESP の
NULL 暗号）が含まれるため、引用符付きで残した。api-client 側で
汚染された読みを写していた doc コメント3箇所も修正し、実ワイヤ値を
固定する単体テストを追加した（型は元々 String でワイヤ挙動は不変）。
(3) `AppIdentification` の `_id`／`id` は削除しなかった: fork の
モデルと POST 実装が示すとおり両者は別の実在フィールドである
（`_id` は MongoDB の（サブ）ドキュメント ObjectId で24桁16進、
`id` は識別自体の識別子で custom／imported 操作の検索キーかつ
一覧応答で射影されるフィールド。custom では `_id` と同値、imported
ではインポート元リストの識別子）。どちらを消しても実ペイロードの
読みが変わるため、仕様側は両方に欠けていた `type: string` の追加と
対応の description 記録のみを行い、写像と生成器向けの指針を
決定記録に残した（`_id`／`id` を区別できる生成器はそのまま生成
可能。progenitor／typify はこのスキーマだけ依然衝突し、その場合は
手書きクライアントの既存写像 `_id` → `id`、`id` → `legacy_id` を
使う）。再検証: openapi-spec-validator 0.9.0 で整形後の仕様が妥当、
openapi-typescript 7.13.0 が全仕様の生成に成功、progenitor 0.17.1
の縮小文書では以前壊れた形状が通過し（`/version` は operationId
なしで元のエラーを再現し、追加後は生成成功。enum スキーマ群と
dhcp 削除オペレーションも生成成功）、失敗は上記の `AppIdentification`
名前衝突のみ（加えて、複数ボディ型を持つオペレーションに対する
progenitor 既知の制限 `response_types.len() <= 1` は別件として
今回発生条件を切り分けた。仕様の欠陥ではない）。Backend と
api-client のテストは全通過し、deviations 記録の付け替えは不要
だった（整形した形状は注釈付き比較面に現れない）。検証水準は
正直に「fork ソース＋パーサ＋生成器」であり、Node Backend の実走は
行っていない。同じパッチで、パッチ50由来の既存不具合
（`backend/src/resources.rs` の doc コメント2箇所が doc ゲートを
落としていた private リンク）もプレーン表記化して同梱した。
2026-12-08 に AG-03（System Checker の自動修復なし）を解決:
パッチ53 で、「安全な範囲に限って実装する」という本人の決定に
基づき、可逆・冪等・非破壊な修復だけを行単位で提供するように
した。修復可能は2種: **Hugepages** — `/proc/sys/vm/nr_hugepages`
へ 1024 を実行時に書き込む（原典の修復の実行時半分。実際に
付与された値は読み戻して報告する）。ただし `vpp` サービス
実行中は保留する（実行中の VPP はページを起動時にしか取らず、
その下で 2 GiB を確保しても再起動まで利益がないため）。
**Service \<unit\>** — プローブ対象ユニット（`vpp`／`frr`／
`zebra-rs`／`reflexion-agent`）が inactive／failed の場合の
`systemctl start`（遷移中の状態にはボタンではなく説明文を出す）。
修復はすべて収集した事実から `sysinfo::evaluate` が決め
（`Check.fix`／`fix_note`）、root が必要で（UI が root でない
場合は注記付きで保留）、Checker の Fix ボタンから POST 確認
ページ（`GET`／`POST /checker/fix`、Advanced の危険ゾーンと
同じ型）を経た明示操作でのみ実行される。POST はチェック名を
再評価結果に対して解決するため、クライアント由来の値が
コマンドに届くことはなく、ユニット名もプローブ対象以外は
拒否する。実行後はその行を再評価し、新しい判定を修復の
要約とともに表示する。失敗時はコマンドのエラーをそのまま
報告する。それ以外は確定した範囲ルールにより助言のみ:
OS（アップグレードは可逆でない）、CPU コア／メモリ／NIC
（ハードウェア）、ディスク（空けることはデータ削除）、
管理バックエンド（ネットワーク設定かサーバ側の変更）。
internal-design §4 と user-guide §3（日英）を更新した。
2026-12-09 に AG-04（Agent UI の TLS なし）を解決:
パッチ54 で、「Backend と同じ証明書方式にする」という本人の
決定に基づき、証明書ペアを設定すると UI の単一ポートが
HTTPS になるようにした。設定面は `--https-cert`／
`--https-cert-key` フラグ、または `REFLEXION_UI_HTTPS_CERT`／
`REFLEXION_UI_HTTPS_CERT_KEY` 環境変数（フラグ優先という
agent の通常順序。Edge プレイブックは
`edge_agent_ui_https_cert`／`edge_agent_ui_https_cert_key`
変数で環境変数側を供給）。三態は Backend の方式
（`backend/src/tls.rs`、BE-06）と同じで、両方未設定なら
平文 HTTP のみ（起動ログに明記）、両方設定され読み込めれば
HTTPS、片方のみ・読み込み不能・ペア不一致ならファイル名を
挙げて起動失敗。TLS は rustls で終端し（暗号プロバイダは
Backend のパッチ31の教訓どおり最初から `ring` に固定）、
内側の手書き HTTP/1.1 処理は不変。Backend との意図的な
差異は形状から来るもので、Backend はリスナ2つで
HTTP→HTTPS 307 リダイレクトだが、UI はポートが1つなので
ペア設定中はそのポートは TLS のみ（平文の併用も
リダイレクトもなく、`http://` のブックマークは使えなく
なる）。TLS 有効時はセッションクッキーに `Secure` が付き、
ログイン／セッションの挙動と bind 規則はそれ以外不変
（パスワードなし＋ペアありでもループバック限定のまま
HTTPS）。テストは三態とパス解決の単体テストに加え、
フィクスチャ CA で検証する rustls ハンドシェイク、TLS
越しのログインフローでの `Secure` クッキー確認、平文 HTTP
の回帰実行まで通した（フィクスチャは Backend と同じ配置で
`edge/agent/tests/fixtures/tls/`）。internal-design §4 と
user-guide §3.1（日英）を更新した。
2026-12-09 に AG-05（fwagent `configure` ツリー未実装）を解決:
パッチ55 で、本人の指示によりパッチ19の決定を覆し、router
分岐を実装した。ただし第二の書き手ではなく、望ましい状態の
第二の*生産者*としてである。`configure router interfaces
create/delete` と `configure router span create/delete` は
ローカルリクエストストア（状態ディレクトリの
`local-requests.json`、`edge/agent/src/localcfg.rs`）を編集し、
適用済み（バックエンド）集合とストアの和集合を、チャネルが
使うのと同じ sync エンジンで converge する。エンジン構築は
`cli::build_engine` に移し、デーモンと逐語的に共有する。
新しいローカル専用 verb（`add-local-interface` /
`remove-local-interface`、`add-local-span` /
`remove-local-span`）が通常の変換層を通る。VPP データ
プレーンではストア割当 id 付き tapv2 デバイス
（`create tap id <n> host-if-name …`。明示 id はピン版数
27.02 ツリーで検証済みで、名前 `tap<n>` が決定的になる。
自己記述的なリクエストにより delete が単独で teardown を
描けるため、delete の converge の結果プランが
`delete tap tap<n>` をターゲットへ運ぶ）。カーネル系
プレーンでは `ip tuntap` デバイスで、作成／削除行は実
ターゲットで機械的に反転する。インタフェースは変換の
インタフェース表に登録されるため、同一集合のポリシーや
スパンから参照できる。OSPF はアドレスをエリア 0.0.0.0 へ
広告し、BGP は集合に BGP 設定があればそこへ広告する
（無ければ注記）。原典が稼働中デーモンに対して無条件に
広告する形の写しである。zebra-rs プレーンでは両方とも
YAML 文書に入る。優先順位は原典と flexiManage の実際の
関係を写す。原典の命令的変更（`fwagent.py` の
`handle_cli_command` → `fwutils` / `fwrouter_api`）は
保存済み設定に入らず、start-router の再構築で消える。
すなわち、バックエンド設定が権威であり、バックエンドの
`sync-device` プッシュはエンジンの差分でローカル slice を
撤回しストアを消去する。増分ジョブはそのまま残し、
`reset`／設定クリアはストアも適用済み状態と一緒に消す。
開示する差異（いずれも影響するプランに注記）: fork の
VPPSB tun フレーバー（原典の既定）と `--no-vppsb` は上流に
等価物がない（tapv2 は常にホスト側を持つ tap で、上流に
tun デバイスタイプはない。ピン版数ツリーに tun プラグイン
は同梱されていない）。原典の作成時 feature attach
（`apply_features_on_interface` による NAT/firewall/QoS/
multilink）は命令的だが、ここでは宣言的である。delete は
`--dev-id` キーである（原典は `--vpp-if-name` キー。その
表記も受理しストアに対して解決する）。`--addr NONE` で
OSPF 有効の場合は、デーモンに対して失敗する代わりに
何も広告しない。対象が実在しない分岐はパッチ19の経路別
回答を維持する。`pppoe interfaces …`（PPPoE サブシステム
なし。原典はデーモンの pppoe マネージャ状態を書く）、
`jobs update`（ローカルのジョブ DB なし。原典は
`.jobs.sqlite` の行を更新する）、`agent connection
recovery stop`（回復 netplan ウォッチドッグなし。AG-10）。
テスト: ストアの往復／upsert／マージ、4 verb の VPP／
カーネル／zebra プレーンでの変換（NONE アドレス、長すぎる
ホスト名、同一集合内と単独の teardown、名前マップと
インタフェース表によるスパン送信元解決を含む）、ファイル
ターゲットに対する CLI の create/delete/span の end-to-end、
検証エラー、非対応経路、設定プッシュ時のチャネルによる
ストア消去。internal-design §4（日英）を更新した。新しい
プラン行の実 VPP での実地実行は、他の全プラン節と同様に
ED-02 に残る。
2026-12-09 に AG-06 の applications 部分を解決:
パッチ56 で、本人のハイブリッド方式の決定により、
applications は sync エンジンの隣にあるジョブ駆動
ライフサイクルとして実装した（`edge/agent/src/applications.rs`、
原典と同じ分離）。5つの verb（`add-app-install` /
`remove-app-install` / `add-app-config` /
`remove-app-config` / `exec-app-action`）は状態
ディレクトリのレジストリ（`applications.json`）に対して
動き、バックエンドの `aggregated` ラッパーは
サブリクエスト単位に配送し、sync 集合内のアプリ
リクエストは分離して設定の収束後に実行する。統計は
`get-device-stats` の `application_stats` に乗り、
`start/stop -a`、`stop` の既定のアプリ停止、
`show --database applications`、reset 時の uninstall も
配線した。2つの種別がある。*ホスト常駐型*
（monitorntop のみ）: ntop パッケージ一式と PF_RING
モジュールはホスト側プロビジョニング（Edge Ansible の
opt-in ロール `edge_ntop`。keyring＋deb822 ソースで、
26.04 の apt に無い原典の apt-key フローは使わない）。
エージェントは ntopng サービス、`ntopng.conf` /
`ntopng_db.json`、AG-05 のローカルリクエストストア
経由の tap/SPAN ミラーを管理し、パッケージ不在時は
install が明示エラーになる。PF_RING はモジュールが
ロードされていれば使い、無ければ通常キャプチャへの
フォールバックを注記する。`exec-app-action` は原典の
5つの REST アクションをプロキシする。*コンテナ型*
（remotevpn と一般アドオン）: Docker（opt-in ロール
`edge_docker` が docker.io を導入）を `docker` CLI
経由で駆動する。remotevpn ではジョブパラメータから
設定ディレクトリを生成し（server.conf、証明書5点
（鍵素材は 0600）、auth/up/down/client-connect フック、
クライアント経路スナップショット）、ホストネットワークの
コンテナで OpenVPN を動かし、tap＋tc ミラーの配線は
ローカルストア経由である。ユーザ認証フックは原典
`auth.py` のシェル移植である（JWT の `server` claim の
許可照合、デバイス情報をマージして
`{server}/api/auth/tokens/verify` へ POST、`local` を
含むサーバでは TLS 検証を省略）。ハイブリッド方式は
入手可能性の調査を経て選ばれた。flexiWAN のアプリ
カタログは運営終了したクラウドの背後にあるバックエンド
DB で（生きたストアはない）、存在するのは同梱2つの
Python プラグインだけで、どちらも apt-key 前提の
インストーラと死んだパッケージリポジトリのため 26.04
ではそのまま壊れる。意識的逸脱（internal-design §4 に
記録）: aggregated ジョブと sync 集合に原典の API 跨ぎ
ロールバックはない。クライアント経路は
configure/start 時点のスナップショットで、接続ごとの
OSPF/BGP 学習経路は配布しない。monitorntop の
uninstall はホストパッケージを残す（playbook の共有
プロビジョニング。原典は削除した）。remotevpn の既定
イメージ `kylemanna/openvpn` は未検証である（開発環境に
Docker デーモンが無く、ライフサイクルロジックは
スクリプト化フェイク（偽 docker/systemctl ランナーと
偽 REST クライアント）で両種別の
install→configure→start→統計→stop→remove と前提不在の
エラー経路を検証した。エージェントのゲートは
277 lib＋4 bin テストで通過）。AG-06 の残り2つ
（LTE/WiFi の所有、接続回復ウォッチドッグ）は新項目
AG-10 に分離したため未決件数は不変である。レジスタの
訂正も記録する。AG-06 の証拠が挙げた `add-application`
verb はルータ API のトラフィック識別（アプリ分類）の
verb であり、アドオンの verb ではない。アドオンの表面は
上記5 verb である（分類側は ED-11 の領域）。
2026-12-09 に AG-07 を解決: パッチ57 で3点すべてを実装した。
(a) 実注入（`edge/agent/src/inject.rs`）: RPC を持たない原則は
維持し、`cli … inject_requests` はリクエストセットを状態
ディレクトリの `inbox/<id>.json` に置き（stage＋rename）、
稼働中デーモンのウォッチャースレッドが backend ジョブと
同じ入口（`client::handle_request`）で処理して
`<id>.result.json` に結果を書く。戻り値は原典の形状
（セットは `{"ok": 1}`、単一リクエストはその応答本体、
`ignore_errors` なしの失敗は `{"ok": 0, "error": …}` で残りを
実行しない）。Pyro の同期 RPC との残存差異は明記した:
inbox はキューである（デーモン不在時の投入は拒否されず
次回起動時に処理される）、配送は at-least-once（全 verb が
sync エンジン経由で冪等なので安全）、変換はデーモン側の
設定で行われる（CLI の `--plane` 等は検証＋注記のみとなり、
オフライン検証は `plan` に一本化）。`-t` テンプレートは
原典の YAML にも対応（`fwutils.replace_file_variables` の
構造的置換を再現。`devices:` のハードウェア節は DMI の
vendor/product で選択し globals にマージ）。
(b) デーモンファイル（`edge/agent/src/daemonconf.rs`）:
`-c fwagent_conf.yaml` と `-d debug_conf.yaml` を読むように
した。適用は5つ（`agent.server`（フラグ優先）、`agent.uuid`
（machine-id 上書き）、`delay_between_chunks`（原典の検証
範囲10〜5000ms に clamp、チャンク間 pacing）、
`daemon.standalone`（接続せず注入のみ処理、登録も不要）、
`agent.requests.ignored`（受信点で `ok: 1` 応答のみ））。
現状と同一の状態を要求する値（証明書検証 on の維持、
debug off、UI 有効、存在しないサブシステムの off、
空の debugger 一覧、profiling off）は note として受理。
それ以外は設定名と理由を挙げて起動失敗（`agent.token`、
`bypass_certificate: true`、`debug: true`、`daemon_socket`、
`logical_interface_ip`、`monitor_wan.*`、`fqdn_resolver.*`、
`watchdog.deadlock.*`、`watchdog.connection` の有効化
（AG-10）、`vrouter.api_read_timeout`、`edgeui.enabled: false`、
STUN/PPPoE/autosense/wan_monitor の feature スイッチ、
空でない debugger 一覧、`profiling.enabled: true`、
未知キー（任意の深さ））。黙って落とす設定はない。
(c) dump の広さ（`edge/agent/src/dump.rs`）: 原典の
プローブ表111件（`g_dumpers`＋`dump_all` の追加分）を
CommandRunner シーム経由で再現。VPP コマンドはピン版数
27.02 の上流表記（`show ikev2 …`、`show classify tables`、
nat44 の `verbose` なし、`systemd-resolve` の後継
`resolvectl`）。`vpp_acl_dump` は `show acl-plugin acl`、
1:1 アクションは LAN-NAT プラグインの
`show reflexion-lannat` へ写像。`fwagent show …` 系は
CLI 自身のレンダラを再利用。`fwagent_conf` は状態
ディレクトリのホワイトリストコピー（identity／トークン／
パスワード／simulate／inbox は構造的に除外し、その旨を
`_contents.txt` に明記）。全プローブが必ずメンバーを出す:
失敗は失敗文、空コピーは `_missing.txt`、16MiB 超は
`_skipped.txt`、VPP 停止時の VPP プローブは「vpp not
running」の記録（原典は無言でスキップ）、存在しない
サブシステムは理由つき unavailable 記録（autosense、
PPPoE、hostapd ×2、LTE ファイル、アプリの dump フック、
fwagent_logs のファイル配置、tap-inject ×2、DPDK HQoS ×2、
fwabf の link/attach 一覧）。`probe-index.txt` に全
プローブの処分を一覧する。full 専用の追加はローテート
済みログのコピーと VPP コアダンプの「一覧のみ」（本体は
コピーしない）。full の既定名は
`fwdump-<host>-full-<ts>.tar.gz`。保持は `write_dump` が
書き込み後に種別ごと最新3件へ剪定する（原典は作成前に
剪定するため一時的に4件になりうる点が差異）。
検証: エージェントのフルゲート（fmt／clippy／test／doc）
通過、301 lib＋4 bin テスト（注入の往復・失敗順序・
ignore-errors・ignored verb・ウォッチャーを偽デーモン
ハーネスで、daemonconf の処分を原典サンプルで、プローブを
偽ランナーで）、実バイナリのスモーク（standalone デーモンが
キュー済みと新規の注入を処理、不正な conf は設定名つきで
拒否、probe index つき dump）も実施。
2026-12-09 に AG-08 を解決: パッチ58。本人の方針決定と、
それに伴う挙動の整合による解決であり、**モデム対応を
実装したのではない**。決定: 対象とするモデム機種は
定まっていないため、LTE/WiFi はカーネルに委任する。
agent はモデムツールを持たない（ModemManager／QMI／
AT コマンドなし、SIM／APN／バンド制御なし、WiFi の
モード／SSID 管理なし）。挙動の整合: deviceType が
`lte`／`wifi` の `add-interface` は誤解を招く
「deferred to a later slice」の注記をやめ（他の
非 DPDK タイプは対象外で注記は不変）、デバイスは
カーネル名で変換のインタフェース表に登録され、
カーネル所有インタフェースとして設定される —
静的アドレス（v4/v6）とリンクアップは全データ
プレーンでホスト `ip` コマンド（デバイスは VPP に
入らない）、DHCP はデバイス自体での取得として注記、
multilink ラベルは VPP プレーン機能として注記で
未生成、同集合内の `remove-interface` は鏡像の
撤去行を描画する。`add-lte`（原典ではモデム検証・
SIM 検証・スロット設定・事業者接続までモデム制御
そのもの）は、plan の注記で方針そのものを答えとする
（適用層がモデムを設定するという約束はしない）。
LTE/WiFi の読み取り／操作 verb は設計として現形状を
維持する（AG-09 の (3) も同形で閉じた）:
`get-lte-info`／`get-wifi-info` はバックエンドの
モデムなし形状を恒久的に返し、`reset-lte`／
`modify-lte-pin` はハードウェア不在を示唆せず方針を
理由として失敗する。AG-10 は接続回復ウォッチドッグ
のみに縮小した。NetworkManager の留保も決定とともに
記録する: カーネルへの指示チャネルとして
NetworkManager（nmcli）を使うこと — 特に `ip` 直叩き
では表現できない接続 bring-up について — は許容する。
現行の変換が emit する範囲は既存のホスト経路で
足りるため、NM 実装そのものは新規項目 AG-11 として
登録し、具体的な必要が生じた時点で取り上げる。
モデム固有ツールは、その許容のどの読み方でも対象外
である（agent の範囲は NM がカーネル netdev として
扱える範囲）。テスト: 変換層の LTE/WiFi 扱い
（VPP／カーネル両プレーン、DHCP、同集合 remove、
`add-lte` の回答、他タイプの注記不変）と、文言を
変えたモデム回答のクライアントハンドラテスト。
エージェントのゲート通過、307 lib＋4 bin テスト。
2026-12-09 に AG-10 を解決: パッチ59。接続回復
ウォッチドッグを実装した（`edge/agent/src/recovery.rs`）。
原典の設計（`fwwatchdog.py`／`fwrecover_connection.py`
で裏取り: 接続ループが接続試行の結果を報告し、永続化
された失敗カウンタが最初の失敗を無視し、2回目から
回復の梯子 — `watchdog.connection.router_cfg_window`
（既定240秒、0は回復全体の無効化）内のルータ停止、
回復 netplan、autosense の工場出荷リセット、再起動 —
が始まり、各段に再接続失敗2回の試行が与えられ、状態は
通して永続化される）を、reflexion の形に写したもの。
梯子はこの構成が持つ唯一の回復 — 前回適用済みの設定 —
に畳まれる。sync エンジンは設定変更が成功するたびに
置き換えた適用済み状態をスナップショットし
（`applied-previous.json`）、デーモンがウォッチドッグの
設定変更時刻を記録する設定適用フックを発火する。
チャネルは接続試行の結果をウォッチドッグへ供給し
（レコード `recovery.json` は供給のたびに読み直し、
遷移のたびに永続化するので、武装したエピソードは、
悪い設定が引き起こす再起動を含め agent の再起動を
生き延びる）、連続失敗2回目に、変更がウィンドウ内で
スナップショットがあれば、エンジン経由でスナップ
ショットへ再収束させる（`SyncEngine::rollback_to_previous`
— ウォッチドッグはトリガーであり第2の書き手ではない。
ロールバックはスナップショットを回転させずフックも
発火しない）。判定はその後の再接続結果による
（さらに2回失敗で FAILED、成功で RECOVERED。backend の
プッシュがロールバック済み設定に取って代わると消える）。
`watchdog.connection.enabled`／`router_cfg_window` は
パッチ57の起動失敗リストから daemonconf の「適用」へ
移した（既定は不変: on、240秒。負のウィンドウは設定名を
挙げてロード失敗）。`show --watchdog connection` は
永続化された状態名とレコードを報告し、
`configure agent connection recovery stop` はレコードを
解除し、ロールバックが有効な間は置き換えられた
リクエストセットをエンジン経由で再適用する — 原典の
単独の回復停止操作（デーモンの状態機械に触れず、回復が
無効化した netplan ファイルを復元する）をこの agent の
ストアに対する形にしたもの。意識的逸脱（モジュールと
internal-design §4 に記録）: netplan／autosense／再起動の
段には等価物がない（agent が所有する netplan ファイルは
なく、autosense はなく、ホスト再起動の権限もない）ため、
段が開始できないか試行を使い切ると FAILED に落ちる
（原典の梯子を使い切った状態）。原典の WAN モニタによる
拒否（インターネットに届く間は回復しない）には相談
できるプローブがない（ML-07 の品質モニタはリンク品質で
あってインターネット到達性ではない）ため、回復は再接続
失敗だけで進む。失敗したハンドシェイクはすべて試行と
して数える（原典は応答が全くなかった試行だけを数える）。
RECOVERED は新しい失敗列に対して IDLE と同様に武装する
（原典の更新経路には供給すべきアクティブな段が残って
おらず、ディスパッチャがその例外を飲み込むため原典でも
実質何も起きない）。検証の境界: フローは純粋な状態機械
テスト、sync のスナップショット／ロールバックテスト、
ファイルターゲットに対するチャネル供給テストで覆った
（武装→ロールバック→再接続→回復、武装→試行2回→失敗、
ウィンドウ期限切れ、ウィンドウ0、置き換えた設定を
復元する運用者停止）。開発環境では実際のネットワーク
再設定は行っていない。実機での実挙動は ED-02 の範囲。
エージェントのゲート通過、327 lib＋4 bin テスト。
2026-12-09 に ED-07 を解決: QoS 半分はパッチ60（上記の
ED-07 行のとおり）、multilink 半分はパッチ61。本人の
決定（4つのデータプレーン選択肢がある以上、Kernel でも
multilink を持つ）を受け、§12.3 の提案の3判断点を提案の
方向で確定した: (1) ルーティング権限 — agent 専有の
`ip rule` と専有テーブルを許容し、帯域を文書化して
割り当てた（rule 優先度 20000〜20052、テーブル 200〜252、
ルール53件分。カーネルの既定 rule は 0／32766／32767、
テーブル 253／254／255 は予約、FRR／zebra-rs は main
テーブルへの経路投入だけで fib rule は割り当てないため
衝突しない。容量超過は変換エラー）。(2) load-balancing
— 経路レベルの等価物は ECMP（フローハッシュ）とし、
VPP 形態のパケット毎分散との意味の差はポリシーの
記述場所（設計 §12.3 と変換の開示注記）で明示する。
(3) wan-rx attach — 経路レベルでは表現できず、数えて
注記する縮退。実装（`edge/agent/src/kernelml.rs`）:
変換は Kernel プランにポリシー行とトンネルのリンク行を
操舵の入力として残し、prefix ルール毎に agent 専有の
rule＋テーブル（中身は選択中リンクへの経路。drop は
blackhole、by-destination は rule を置かない）を置く。
選択は ml-core を共用（agent が ml-core に依存）:
priority は usable な最初のラベル、link-quality は
VPP 形態と同一の適格性・ヒステリシス・best-effort、
load-balancing は usable な全ラベルの ECMP 集合。
usable はデバイスの operstate、品質は link-quality に
のみ効く。適用は sync 時（実ターゲット経由、品質は
10秒以内の保存済みサンプル）と常駐操舵ループ
（ML-07 モニタの周期で applied 状態を読み直し冪等に
reconcile、自前の帯域にしか触らない）の二経路。状態は
`kernel-multilink.json` に永続化。フェイルセーフ:
10秒より古い品質は使わず、applied 状態が読めない／
reconcile が3サイクル連続失敗したら帯域を全て外して
通常経路へ戻す。ポリシーレベルの load-balancing に
よるグループ回転は再現しない（パケットレベルの仕掛け。
設計 §12.3 に明記）。cradle には適用しない（転送は
独自 eBPF パイプラインで経路は zebra-rs からの gRPC
tee 供給、カーネルのポリシー経路を参照しないため）。
残件は ED-08 に畳んだ。検証はフェイクのカーネルと
品質供給に対する操舵判断・reconcile のテストと
sync エンジンの統合テストまで。実経路の操作はこの
環境では不可（cap_net_admin なし）で、実機確認は
ED-02／Phase 6。エージェントのゲート通過、
348 lib＋4 bin テスト。
2026-12-09 に ED-10 を解決: 設計は phase5-design §12.5。
第1部（Kernel／Cradle）では、§11.8 で候補として記録した
strongSwan を IKE デーモンとして採用した。変換層は既存の
ikev2 モデルを swanctl 設定として描画し、プランの host file
（`/etc/swanctl/conf.d/reflexion.conf`、PSK を含むため
0600）に載せる。接続は `tunnel-<id>` で、`local_addrs`／
`remote_addrs`／`version = 2` を持ち、IKE proposal は
`<enc>[-<integ>]-<dh>`、ESP proposal は
`<enc>[-<integ>]` とし、モデルの独立した `pfs` が true の
ときだけ DH グループを付ける（esp の dh-group、無ければ
ike のもの）。`ike_lifetime` は接続の `rekey_time`、
`lifetime` は child の `rekey_time` とし、backend の 0 は
未設定センチネルなので省略する。replay は child の
`replay_window = 512` を常時描画し、initiator は child の
`start_action = start` とする。TS はモデルから描画し、
無い場合は GRE エンドポイント（`{src}/32[gre]`／
`{dst}/32[gre]`）を使う。PSK 認証は
`secrets.ike-tunnel-<id>`、証明書認証は `pubkey` とし、
remote の id は原典どおり `<remote-id>-<tunnel-id>` に
修飾し、リモート証明書は `/etc/swanctl/x509/` 配下
（0644、原典のファイル名規則）に配置する。アルゴリズム名は
VPP 表の語彙から写像し（aes-cbc→`aes<bits>`、
aes-ctr→`aes<bits>ctr`、aes-gcm-16→`aes<bits>gcm16`
で完全性成分なし、sha1-96→sha1、hmac-sha2-*→
sha256/384/512、modp／ecp 各群）、写像できない名前は
推測せず変換エラーにする。数えて注記する縮退は、TS の
ポート範囲、DH グループの無い PFS 要求（esp proposal
自体が無い場合を含む）、responder 形で strongSwan の
既定 proposal に委ねること。DPD はモデルにパラメータ
自体が無い（原典変換層にも backend 設定にも無い）ため
写像するものが無く、strongSwan の既定（無効）が適用
される旨を §12.5 に記録した。ローカル証明書はトンネル
設定では運ばれない（原典でもデバイス生成）ため local は
証明書を名前指定せず、charon の資格情報ストアから
選ばせる。デバイス証明書生成 verb は本項目の範囲外で
未実装のまま。GRE デバイスは psk 形のものから静的 xfrm
state を除いた形で、psk／none の静的 xfrm 描画は不変。
第2部（VPP 系）では、プランに `host_files` 節
（`{path, mode, content}`、旧 applied 状態との互換のため
serde 既定値あり。sync の diff／描画にも含む）を新設し、
汎用実ターゲットに両部共通の host file 実行器を持たせた:
結果プランへの収束（変更ファイルは mode 付きで stage
書き込み、消えたファイルは削除、記録は
`host-files.json`）、適用順は host_commands の直後・
vpp_cli／vpp_api の前で、ikev2 profile の auth 呼び出しが
名指すパスに証明書が先に在ることが保証される。変換層は
リモート証明書を
`/var/lib/reflexion-agent/ikev2/remote_certificate_<remote-id>.pem`
（0644）の host file として運び、ProdVppApiOps の既定
cert dir は変換層の定数 `IKEV2_CERT_DIR` に一致させた。
証明書モードで remote-device-id が無い場合はファイル名が
付けられないため変換エラー。swanctl の規律は、設定内容が
変わった場合のみ発火し、消えた接続は
`swanctl --terminate --ike`（best-effort、失敗はジャーナルに
明記）、残る設定は `swanctl --load-all`（失敗は致命的）。
swanctl に unload は無いため、消えた接続の定義自体は
charon 再起動まで残るが、ファイルと SA は残らない。
この性質は §12.5 に明記した。スナップショットは host file の
旧バイト＋旧 mode と記録自体を対象とし、charon のロード
状態は sync エンジンの前プラン再適用で再収束させる
（host_config と同じ規律）。Edge Ansible には
`edge_strongswan`（既定 false、docker／ntop と同じ opt-in
方式）を追加し、strongswan-swanctl／strongswan-charon／
charon-systemd の導入、`/etc/swanctl/conf.d` と
`/etc/swanctl/x509` の用意、strongswan ユニットの起動を
行い、teardown も対向させた。パッケージ構成とユニット名は
Ubuntu の charon-systemd 前提で、26.04 の実走はまだない。
検証は変換フィクスチャ（PSK 全パラメータの swanctl 全文
一致、Cradle の証明書／responder 形、数え注記、写像不能
エラー、VPP 側 host file の形）と実行器テスト
（write/rotate/remove とパーミッション、load-all／
terminate の規律と無変更再適用の無動作、profile の auth
呼び出し時点で証明書が在ること、接続名パーサ）、sync の
diff／描画テストまでで、エージェントのゲート通過、
365 lib＋4 bin テスト。実 strongSwan の交渉や実 charon への
ロードはこの環境では不可（描画＋実行器テストが境界）で、
実機の IKE 挙動は ED-02／Phase 6 に残る。
2026-12-10 に ED-11 を解決: 設計は phase5-design §12.6。
ループは fork VPP の属性プラミング（ACL user 属性→
分類器→QoS バッファメタデータ。fork 専用 API
`classifier_acls_set_acls`／`classifier_acls_set_interface_policer`
で設定）を複製せず、reflexion 自前の機械の中で閉じる:
アプリの IP ルール（宛先形＋送信元形。原典の2本の ACL に
対応）で分類し、マークする DSCP を (serviceClass,
importance) から既存 QoS テーブル経由で導出し
（traffic map→キュー→その DSCP rewrite。egress map の
導出と同一。無い組は best-effort キュー、rewrite の無い
キューは CS0）、既存の QoS に消費させる（VPP の egress
map／qos_mark、カーネルの DSCP キー HTB 分類）。更新
パスはワイヤ自体のもの: backend は組織の全リストを送り、
`add-application` はレジストリを丸ごと置換する（原典
ルータ API の模擬 remove→add と同じ意味論。sync
エンジンの増分経路でも singleton として upsert される）、
`remove-application` は空にし、描画は `finish()` へ
遅延して導出が集合全体を見る。VPP 系は上流 classify
プラグインのみ（classify 3メッセージと policer_add_del
の CRC はピン版数 26.06／27.02 で同一:
classify_add_del_table 0x6849e39e、
classify_add_del_session 0xf20879f0、
policer_classify_set_interface 0xde7ad708、
policer_add_del 0x2b31dd38。セッションの hit-next
index がポリサ index を運ぶことは `vnet_classify.h` の
`unformat_policer_next_index` 登録で裏取り）。classify
テーブルは mask 形状毎に作り宛先形→送信元形に
チェーンし、ポート範囲は16ビットポートフィールド上の
dyadic ブロック（value/mask）へ厳密に分解する
（classify に範囲符号化はなく、近似はしない）。ポリサは
2系統: マーカーポリサは組毎に1つで全アクション
mark-and-transmit（導出 DSCP。レート無関係のため
10 Gbps 固定）、閾値ポリサは QoS ポリシーの
インタフェース×組毎に1つで 1R2C（RX×その重要度の
閾値％、conform はマーキング、low／medium の超過は
drop、high は決して落とさない＝原典の規則）。
消費者の配線: ポリシーインタフェースでは分類が
attach され（classification_attached）、閾値ポリサ群が
パッチ47の共有分類ポリサ（作成のみ・attach は計数）を
置き換え、パッチ47の attach 計数は識別が描画される
集合では per-(class, importance) 形で閉じる。会計の
差異は開示する: 原典は分類トラフィック全体を1つの
2R3C で色付けするが、reflexion は組毎の 1R2C で数え、
集約の色判定は再現しない。識別が描画されない集合では
attach は理由を更新して計数のまま。applier は分類を
節として収束させる（`VppApiOps::appid_converge`）:
desired は純粋計算（`appid_desired`）し、差異があれば
全体を再構築する（テーブルのチェーン配線は作成時に
しか決められないため。識別の変更は設定イベントで
状態は小さい）。agent 再起動時は同名ポリサを付け替えて
index を学ぶ（クライアント切片に名前照会は無い）。
再構築の途中失敗で残るテーブルは attach されず
セッションも無い。カーネル系は、管理テーブル
`ip reflexion` の専用チェーン `classify`（forward
フック、priority -10、フィルタチェーンより前）が
ルール毎に導出 DSCP と traversal 局所の meta mark
（分類済みビット｜重要度 id）を付け、分類ポリサは
色ラダーになる: ポリシーインタフェース毎に分類済み
トラフィック全体を数える共有 limit カウンタ2本
（low／medium レート＝RX×閾値％、バーストは原典の
ポリサ規則）が mark に色ビットを立て、重要度キーで
drop する（low は low 超過、medium は medium 超過、
high は落とさない）。カウンタが共有である点は原典の
集約色付けと一致する（VPP 形との差）。パッチ60の
計数2件は、集合に識別があれば閉じ（traffic map は
導出が消費し、閾値はラダーとして作用する）、無ければ
理由を更新して計数のまま。数えて残すもの（理由は
新しい事実で更新）: firewall／multilink の
trafficId／trafficTags 参照ルールの展開はしない
（機械は QoS 向けの分類＋マーキングであり、展開は
別の未実装機能。4箇所の変換注記の文言を実態に
合わせた）、FQDN ルール（リゾルバサブシステムが
無く、`fqdn_resolver.*` は daemonconf の起動失敗の
まま）、未知の serviceClass／importance のアプリ
（アプリ単位で計数。backend スキーマが serviceClass を
自由文字列とするためエラーにはしない）、VPP の
トンネルインタフェースへの attach（トンネル数を
数えて注記。外向き内側はカプセル化前に LAN/WAN で
分類される）、カーネルで TCP/UDP 以外にポート付きの
ルール（nft でポートマッチできず、ポート無しに
広げない）。不正な ip／ports／protocol は変換エラー
（backend も同じフィールドを検証）。検証はプレーン
毎の変換フィクスチャ（分類ルールと導出マーキング
— signalling/high の DNS アプリで DSCP 34 —、置換／
remove の更新意味論、FQDN と未知語彙の計数、カーネルの
ラダーのレート、cradle の nftables 形、不正形状の
エラー）、vppgen の符号化フィクスチャ（classify
3メッセージ、マーカ／閾値ポリサ設定、ポート範囲
分解、セッションマッチ構築）、applier の planner／
パース／ディスパッチテスト、sync エンジンの singleton
置換テストまでで、エージェントのゲート通過、
382 lib＋4 bin テスト。実トラフィックの分類はこの
環境では不可（`nft -c` の構文チェックも netlink が
サンドボックスで遮断され実行できない）で、描画＋
フィクスチャが境界。実機確認は ED-02／Phase 6。
2026-12-10 に ED-15 を解決: 設計は phase5-design §12.7。
fork の半構築機能を reflexion 側で補完する形の解決
である。原典の裏取り（fork ソースで確認）: 管理側は
完成している — 組織レベルの再利用オブジェクト
`linkMonitors`（`{name, type: icmp|http, servers[]/
urls[], timeout ms（既定2000）、threshold は成功率％
（既定60）、attempts（既定3）}`、CRUD は
`/api/linkmonitors`、golden master に収載され reflexion
の backend 汎用 CRUD と api-client には実装済み）で、
アタッチは WAN インタフェースの `monitorInternet`
設定が担う。デバイス側は半構築: 原典 agent のワイヤは
存在し（`add-link-monitor` ジョブ `{id, icmp|http:
{servers/urls, timeout, attempts, threshold}}` を
system config に保存。translator は意図的な no-op で、
定義は WAN モニタスレッドへの設定入力）、原典の
`FwWanMonitor` がそれを消費する（デフォルトルート
毎に monitorInternet→定義を解決し、無ければ組込み
既定値 — servers 1.1.1.1/8.8.8.8、timeout 1000 ms、
window 20、threshold 12/20。1秒 tick 毎に1ターゲットを
ラウンドロビン、成功で事前充填したスライディング
ウィンドウ、threshold 回数での down/up ヒステリシス、
いずれかのターゲットが up なら connected。効果は
フェイルオーバーの metric ウォーターマーク、QBR 品質
フィード、報告の3つ）。ギャップを名指しする:
aikonlee backend のどこにも LinkMonitor 文書＋
インタフェース参照をデバイスジョブ化するコードは
無い（deviceLogic ブリッジは未構築。fork 自身の
フロントエンド注記が「管理側は完成しているが実
デバイスには効果が無い」と認めている）、管理側の
％閾値（60）から agent 側の回数（12/20＝60％）への
変換も未構築ブリッジの責務のまま残っている。報告は
fork 内に2経路: `get-device-stats` 応答の
`wan_monitoring`（`{<dev_id>: {ifname, rtt,
drop_rate, connected}}`、fork backend の Joi スキーマが
形状を定義し、それ以外の消費者は fork 内に無い）と、
agent のインタフェース報告に載る boolean の
`internetAccess`（backend が device record 上で
yes/no に正規化し、接続性変化イベントと組織ヘルス
集計に使う）。reflexion の補完（backend 変更なし —
stats 変換は未知フィールドを無視し、CRUD は既存）:
変換層が `add-link-monitor`／`modify-link-monitor`
（upsert）／`remove-link-monitor` を受け、プランの
新セクション `link_monitors`／`monitored_links` に
載せる（定義はデータプレーン行を生成しない — 原典の
no-op translator と同じ）。アタッチは WAN の
`add-interface`（両形）と dev_id を持つ静的デフォルト
ルートから捕捉し、解決の意味論は原典どおり
（absent/null のみ無効化、文字列は定義 id、それ以外
— 管理側 boolean を含む — は組込み既定値で有効、
未解決 id は既定値フォールバックを注記で開示）。
sync エンジンは verb を id でキーイングし
（`link-monitor:<id>`、原典の保存キー）、両セクションを
レコード単位で diff しプランテキストに描画する。
モニタは設定であり、sync 経由で収束する — 第2の
書き手にはならない。実行時（`linkmonitor.rs`）は
ML-07 と同じ 1秒 tick スレッドで、その ICMP
トランスポートを再利用する: リンク毎にターゲットを
ラウンドロビンでプローブし、成功で事前充填した
ウィンドウと threshold 回数のヒステリシス、RTT は
除数16の EWMA（初回シード、失敗は混ぜない）、状態を
`link-monitor-state.json` に公開し、fork 自身の2経路
（stats の `wan_monitoring` — 状態がある間だけ、
fork スキーマで任意フィールド — と device-info の
`internetAccess`）で報告する。意識的逸脱（§12.7 に
記録）: (1) 実行時は観測と報告のみでルート metric は
書き換えない（原典のフェイルオーバー駆動は第2の
経路書き手になるため。reflexion のフェイルオーバーは
multilink と経路プロトコルの領分）、(2) HTTP 定義は
運ぶがプローブしない（原典の WAN モニタも icmp
ブランチしか読まない）、(3) ソースデバイス束縛なし
（ML-07 と同じ既知の制限）、(4) drop_rate は最後に
プローブしたターゲットのウィンドウ失敗率を直接使う
（原典の半減平均は表示平滑化）、(5) ％→回数の変換は
欠けたブリッジの責務としてここで定義する: agent 側の
回数形式で届いた定義はそのまま使い、管理側の％形式は
backend CRUD の保存形状で、ジョブを発行する側が変換
する（reflexion の変換層が受けるのは原典が定義した
agent 側の形式）。検証は変換フィクスチャ（定義の
パース／既定値／形状エラー、置換／remove、文字列・
boolean・absent・LAN 除外のアタッチ、ルートアタッチと
デバイス無し注記、未解決 id の開示）、sync テスト
（entity キー、増分 remove、レコード単位のプラン diff
と描画）、スクリプト式フェイクプローバによる実行時
状態機械テスト（楽観的開始、threshold での down／
回復、any-target-up、既定値と未知 id フォールバック、
http 不探、撤回、設定変更リセット、状態ファイル
往復）、両報告チャネルのクライアントテストまでで、
エージェントのゲート通過、400 lib＋4 bin テスト。
実 WAN での実プローブは Phase 6（ED-02）の領分で、
fork backend の実走による `wan_monitoring` の検証は
Joi スキーマのソース確認まで（稼働中の Node backend
では未実施）。
2026-12-10 に ED-16 を解決: 設計は phase5-design
§12.8。原典の裏取り（公式ドキュメント、原典 agent
ソース、fork backend）: 機能の目的は拠点ごとの安定
したローカル IP で、LAN サブネットから独立し、常時
up で、他エッジから到達可能。ユースケースは LAN
インタフェースが落ちていてもデバイスへ直接アクセス
できること（Management > Edge Loopback）。原典
agent のワイヤは通常の `add-interface` で `dev_id`
が `loopback:<n>` のもの（`fwutils.
is_loopback_interface` が接頭辞で分類）。
`get_loopback_interface_id` が `loopback:<n>` を
VPP ループバックインスタンス 16290+n に写像し
（予約範囲 16290..=16299、名前 `loop<…>`、範囲外は
変換失敗）、`create_loopback_instance` で作成、
`params['addr']` を付け、netplan にも反映する。
OSPF 広告は汎用の add-interface 規則で、`routing`
に OSPF が含まれれば `ospf_network_add` が
`network <アドレス> area <ospf.area（既定
0.0.0.0）>` を `router ospf` ブロックへ追加する。
fork backend の管理形状はデバイス文書の
`edgeLoopbacks[]`（`{name: 必須・最大50文字,
ip: 必須・IPv4}`）だが、参照先の
`deviceLogic/edgeLoopback.js` はツリーに存在せず
（ED-15 と同じ半構築）、golden master にも記載が
無い（fork の OpenAPI 未宣言フィールド）。fork の
React 版 DeviceInfo は一覧＋追加＋削除を持ち
`PUT /devices/{id}` に `{edgeLoopbacks: next}` を
送る。reflexion の実装: backend は変更なし
（`update_device` が任意キーをデバイス文書へ
マージし汎用 CRUD がそのまま運ぶことを確認）。
型付きの実ギャップだった api-client に
`EdgeLoopback`（name/ip）と
`DeviceRequest.edge_loopbacks`（wire 名
`edgeLoopbacks`）を追加。変換層は `dev_id` 接頭辞で
`add_edge_loopback` へ dispatch し（原典と同じ
分類）、`<n>` は 0..=9 でなければ範囲を名指す変換
エラー。VPP プレーンでは予約インスタンスの
loopback 作成＋アドレス＋up＋`lcp create`（MAC は
原典が設定しないので付けない）、Kernel/Cradle
プレーンでは同名の dummy デバイスを host コマンド
で作成・アドレス付けし `addr_programmed=false` で
登録（カーネル所有デバイスと同じ規律）。裸 IP は
/32（IPv6 は /128）を付け、不正なアドレスは変換
エラー。OSPF 広告は原典の規則どおりで、`routing`
の文字列形・配列形の両方を受け、FRR は
`network <addr> area <area>`、zebra-rs は host 名の
per-interface area エントリ（AG-05 の local
announce と同じ形）。インタフェース表に登録される
ため経路や `add-ospf-interface` から通常どおり解決
され、sync エンジンの `interface:<dev_id>` キーで
独立に収束する。remove は対称で、VPP は
`lcp delete`＋`delete loopback interface`、
カーネル系は `ip link set down`＋`ip link del`。
Frontend は Dioxus のデバイス詳細に Interfaces
タブ／アクション自体が無かったため、「Edge
loopbacks」節として実装した（完全なデバイス文書
から型付きで読み、一覧＋追加フォーム＋行削除、
書き込みは fork と同じ `{edgeLoopbacks: next}` を
`update_device` で送信）。検証はプレーン毎の変換
フィクスチャ（VPP インスタンス描画、index／CIDR／
IPv6 形、範囲外・不正の拒否、カーネル系 dummy
描画、FRR の network 文（両 routing 形と無指定時の
非広告）、zebra の area エントリ、remove の対称性）、
api-client の往復テスト、frontend の wasm check
まで。実 OSPF 広告と他エッジからの到達性のライブ
確認は Phase 6（ED-02）の領分。
2026-12-10 に ED-17 を解決: 設計は phase5-design
§12.9。原典の裏取り（公式ドキュメント、fork
backend、原典 agent ソース）: 「AI Based Network
Healing」は管理 backend の自動化で、出荷コードの
どこにも学習・ベースライン推定は無い。「AI」は
イベント検出＋レートリミッタ＋通知へのマーケ
ティング名。中核は (1) STUN の公衆 IP/ポート変動
への抑制（`publicAddressLimiter`: 1時間に5回で
当該インタフェースを1時間ブロック。ブロック中は
全トンネルが pending＝デバイス設定から外れて
再構築停止、推奨文付き通知。2分毎の
`releasePendingTunnels` が解除する）と、(2) 自己
修復 reconfig ループ（get-device-info のドリフト
検出→reconfig で収束。エラーは
`reconfigErrorsLimiter`＝1分に5回で1時間ブロック
＋「Failed self-healing」通知）。常時オンで、
ヒーリング自体のポリシーリソースは無い。デルタ
を明示する: この機構は backend に住み主信号は
STUN 観測の公衆アドレス変動だが、reflexion には
STUN サブシステムが無く backend に pending
トンネルの状態機械も無いため、そのままは複製
できない。ドリフト収束の半分は sync エンジンの
常時収束に内在する。reflexion の対応物は agent
側の opt-in エンジン: 運搬は reflexion 設計の
`add-healing-policy` 系 verb がプランの新節
`healing_policies` に載せ（entity キー
`healing-policy:<id>`）、エンジン
（`edge/agent/src/healing.rs`）は消費者／トリガー
であって第2の書き手にはならない。信号は ML-07
の新規公開スナップショット `quality-state.json`
（VPP フィーダとカーネル操舵ループの両方が発行）
とリンクモニタの公開状態（ED-15）。30秒より古い
品質は拒否し、計測されていないトンネルは
`no-signal` と報告して健全とは扱わない（現状、
品質計測は `link-quality` multilink ポリシーが
ML-07 ゲートを開いている間だけ走る）。アクション
は `restart-tunnel`（トンネルの request を除いた
集合→全集合を履歴不記録の `SyncEngine::resync`
で再収束。AG-10 のロールバック用スナップショット
がトンネルの無い中間集合になることはない。除去
失敗時は全集合を戻してからエラー）と `report`
（記録のみ。リンクポリシーに許される唯一の
アクションで、変換時に restart を拒否する）。
ガードレール: `sustain-cycles` 回の連続違反で
発火（既定3）、`cooldown-secs` のクールダウン
（既定900）、`max-attempts` 回で打ち止め（既定3。
健全観測でスタンドダウンし予算も戻る）。全
トリガー・結果は `healing-state.json` の監査
ログ（上限100件）に残し、stats の `healing`
フィールドと `show --healing status` で公開する。
設計から外したもの: STUN 変動抑制と pending
トンネル状態（基盤が無い）、推奨文の生成
（監査記録がトリガーの事実を運ぶ）、ヒーリング
からの操舵作動（multilink の領分）。検証は変換
フィクスチャ、sync のキー／diff／描画、モニタの
スナップショット公開、スクリプト式信号フィード
による決定ループ（発火、クールダウン、上限
停止、回復スタンドダウン、古い品質の拒否）、
ファイルターゲットでの実行器（再収束と AG-10
スナップショット不変の証明）、stats／CLI の
報告テストまで。agent ゲート通過（lib 427＋
bin 4件）。実トンネルでの実修復は Phase 6
（ED-02）の領分で、実トンネルを修復したとは
主張しない。
2026-12-10 に ML-02 を解決: **原典を超える
reflexion 拡張**として（本人の決定。fwabf は
IPv4 のみで `attach ip4` が唯一の attach 形であり、
互換ではない）。設計は multilink 設計書 §10。
ML-CORE: `Link.next_hop` を `IpAddr` 化、`Family`
列挙を追加、attach 表と統計をファミリ別キー化し、
`decide()` はパケットとネクストホップのファミリが
一致するリンクだけを選ぶ。既存アクセサは IPv4 の
意味を維持し、`*6` 形とファミリ明示形を追加
（テスト22件）。プラグイン: `ip6-unicast` arc の
`ip6-lookup` 前に第2のフィーチャ登録。ノードは
バージョンニブルで振り分け（宛先フィールド、
`ip6_fib` ルックアップ shim、ACL マッチの
`is_ip6` フラグ — ACL のルックアップコンテキストは
1つで両ファミリを扱う）。リンクはファミリ多相で、
新しい `fwabf_link6_add_del` が16バイトの
ネクストホップを運び、DPO は自ファミリのユニ
キャストチェーンに作る。`.api` 表面は**純追加
のみ**で既存メッセージは一切変更していないため、
v4 のバイナリ表面（ID・レイアウト・CRC）は既存
消費者に対してバイト互換。追加は
`fwabf_link6_add_del`、`fwabf_attach6_add_del`、
ポリシー／ラベルの dump＋reset の並行ペア。
ポリシー定義は両ファミリで共有（1つの ACL が
両ファミリのプレフィックスを持てる）し、attach と
カウンタはファミリ別。agent の統計マージは管理側
の統計形状にファミリ次元が無いため両ファミリを
合算する。CLI は API と対（`fwabf attach ip6 …`、
`show fwabf policy6`／`label6`。ML-06 の CLI 制限は
同じく適用）。AGENT: `AclRule` のプレフィックスは
`(IpAddr, len)` でワイヤ形は不変（48バイト記録、
af フラグが元々ファミリを符号化していた） —
IPv6 プレフィックスのプラン ACL 行は従来パースに
失敗して VPP ターゲットが黙って落としていたが、
今は設定される。multilink ターゲットはルール集合の
ファミリが必要とする arc に attach し（ルール空の
場合は従来どおり IPv4 のみ）、両 arc を独立に
収束させ、ルール編集でファミリが変われば attach を
移す。適用済み状態は v6 attach 集合を v4 の隣に
記録する（serde 既定で旧状態も読める）。ML-07
モニタは IPv6 ピアを raw ICMPv6 ソケットで
ICMPv6 echo（タイプ128/129）によりプローブする。
変換層のトンネルピア対応付け規則を IPv6 に一般化
した（128ビットアドレスの最下位ビット反転＝
/127 ペアの相手）ため、IPv4 で描画できる全トンネル
種別が v6 ピアも同じように描画でき、計数縮退が
必要な種別は無かった。カーネル: IPv6 プレフィックスの
ルールは `ip -6` の rule／テーブル空間で同じ規律で
操舵する — 同じ帯域だがスロットと容量は**ファミリ別**
（カーネルの2つの rule 空間は独立）、選択は同ファミリの
リンクのみを名指し、override ゲートはそのファミリの
main テーブル既定経路を読み、フェイルセーフは不変。
永続化したルール記録に既定値付き `v6` フラグが加わり、
拡張前の状態は書かれたとおりの IPv4 集合として読める。
カーネルの既存開示はファミリ毎に適用される
（load-balancing＝ECMP フローハッシュ、wan-rx は
計数注記＝ED-07）。cradle の操舵は両ファミリとも
未実装のまま（ED-08）。拡張しなかったもの（明示）:
アプリケーション識別（ED-11）のルールは IPv4 のみで、
非 IPv4 プレフィックスは従来どおり明示の変換エラーで
拒否する。リンクモニタ（ED-15）のターゲット一覧も
IPv4 のまま。検証: 両ピン版数ツリー（26.06 と
27.02 daily）でプラグインのビルド＋CLI ロード
スモーク＋バイナリ API プローブ（新規6メッセージ
全て、ファミリ分割 dump、probe5 形状の v4 回帰）を
実施。agent ゲート通過（lib 436＋bin 4件）、
ml-core 22件。実地未検証: IPv6 トラフィックの
転送は行っていない — 実 IPv6 転送とカウンタ増減は
ML-01／Phase 6（ED-02）の領分。
2026-12-10 に ML-03 を解決: **原典を超える
reflexion 拡張**として。裏取りを先に行った:
fork の multilink ポリシーモデル（backend
`mlpolicies`: name／priority／enabled／
classification の appId・category・serviceClass・
importance／action）にも、デバイスへ送る
`add-multilink-policy` ジョブにも、原典 agent の
変換にも、ポリシー単位の数値品質閾値は無い。
配線すべき既存フィールドは無く、設定フィールド・
プラントークン・プラグインメッセージ・CLI 形は
全て reflexion 自身の表面で、管理側は閾値なしの
まま。設計は multilink 設計書 §11。意味論:
クラスプロファイルへの**フィールド単位の部分
マージ**（完全な置換プロファイルではない）。
各上限は三値（欠落＝継承、数値＝置換、明示の
非拘束＝そのメトリクスを当該ポリシーの適格判定
から外す）で、順位付けメトリクスも同様。上限は
有限・非負、loss は100以下（超える値は黙った
無効化ではなくエラー）。空のオーバーライドは
無しに正規化。set／clear で当該ポリシーの
ヒステリシスを消し、clear でクラスプロファイルへ
正確に戻る。オーバーライド無しの挙動は不変。
ポリシー定義は両ファミリ共有なので両ファミリに
適用。ML-CORE: `RequirementOverride`、
`Engine::effective_requirement`、
`set_policy_requirement_override`（テスト27件）。
プラグイン: `.api` は**純追加のみ**
（`fwabf_policy_quality_requirements_set` — 上限
毎の override／has フラグ対で三値を運ぶ — と、
オーバーライドと実効プロファイルを並べて報告する
dump／details ペア。既存メッセージは不変）。
CLI は既存 `class` 形の隣に
`fwabf quality-requirements policy <id> [...]|clear`
（両形の意味は異なる — class は保存済み
プロファイルのフィールド編集、policy は部分
オーバーライド自体の保存 — ヘルプに明記）。
`show fwabf quality-requirements` はオーバーライド
と実効プロファイルを一覧。AGENT: 変換層は
multilink ルールの任意 `qualityRequirements`
オブジェクトを受け（数値＝置換、JSON null＝
非拘束、欠落＝継承。未知キー・型違い・範囲外は
注記落ちルールでも変換エラー）、ポリシー行末尾に
`requirements <token>` を描画（拡張前の20トークン
行も無しとして読める）。multilink ターゲットは
作成後にオーバーライドを設定し、適用済み状態に
記録（serde 既定値付き）、オーバーライドのみの
変更と clear はその場で適用（ポリシー ID・ACL・
attach 不変）、両トランスポート対応。カーネル:
オーバーライドはルール記録（既定値付き）に乗って
共有 ml-core の適格判定へ届き、カーネル操舵も
実効プロファイルで選択する。オーバーライド変更は
desired 集合の fingerprint 経由で操舵エンジンを
再構築（ヒステリシスリセット、プラグイン側と
同効果）。cradle 操舵は ED-08 のまま。付随修正:
新しい dump が、VPP のバイナリ API は `f64`
フィールドをバイトスワップしない（生成された
endian 変換が no-op）ことを露呈した。agent は
整数フィールドと同様にビッグエンディアンで
符号化していたため、プラグインへ渡す品質値と
クラス上限は全てバイトスワップされて届いていた。
agent の `f64` ライタをホスト順（リトル
エンディアン）に直し、新メッセージと併せて
`fwabf_quality_set` と
`fwabf_quality_requirements_set` も修正。検証:
両ピン版数ツリー（26.06 と 27.02 daily）で
プラグインのビルド＋CLI スモーク（set／実効
プロファイル／非拘束／clear／未知ポリシー・
範囲外エラー）＋バイナリ API の set／dump／clear
往復（各段階で実効プロファイルを assert）。
agent ゲート通過（lib 440＋bin 4件）、ml-core
27件。適格結果の反転自体は ml-core（両ファミリ、
clear で復帰）と kernelml 操舵テストで assert。
実地未検証: 実トラフィックは流していない —
トラフィック下の品質再選択は ML-01／Phase 6
（ED-02）の領分。
FE-02（リッチエディタ不在）はパッチ71（2026-12-11）で解決。
緩い型の全10コレクションにフィールド単位エディタを付けた
（`frontend/src/editor.rs`＋`DocListScreen` の作り替え）。
フィールド仕様（名前、スカラー型、enum 値、必須マーカー）は
ゴールデンマスターのスキーマ由来で、ネストしたルール列
（ML／ファイアウォールのルールとリンクグループ、アプリ識別の
ルール、VRRP デバイス、カタログのバージョン）は追加／削除
できる行エディタ。フォーム越し JSON の安全性: 編集は取得した
ドキュメントの複製（ドラフト）に対して行い、コントロールは
自らがモデル化するパスだけを書き換えるため、未モデル
フィールド（最上位・ネストとも）は編集の往復でそのまま
保持される（コレクション毎の保持テストで固定）。書き込みは
api-client の新規 `create_value`／`update_value` でドラフト
全体を送る（バックエンドが保存済みドキュメントへマージする）。
仕様自体が自由形式の箇所は構造化サブセット＋フォールバック:
QoS の `outbound`／`inbound`／`rules`、ML／ファイアウォールの
`classification`、購入済みアプリの `configuration`、ジョブの
ペイロードはフォーム内 JSON テキストで、raw JSON 表示も高度な
フォールバックとして残る（適用するとドラフトを置換）。
コレクション毎の結果: peer、ML／ファイアウォール／QoS
ポリシー、アプリ識別、VRRP グループは作成／編集／削除の
完全なエディタ（imported なアプリ識別は
`AppIdentImpCustReq` のカスタマイズ3項目だけを編集し、その
部分集合だけを imported エンドポイントへ保存。custom は
ドキュメント全体を保存）。購入済みアプリは `configuration`
だけを編集（configuration オブジェクトとして保存）し削除可。
ジョブ、アプリストアのカタログ、請求書はゴールデンマスターに
書き込みエンドポイントが無いため同じフォームを読み取り専用で
出す（ジョブは削除を維持、カタログには購入を追加）。検証は
バックエンドの受理より厳しくしない（必須マーカー表示、
保存は常時試行、バックエンドのエラーはそのまま表示。
ローカルエラーは解析できないコントロール入力のみで、
ドラフトは無変更）。付随修正: ジョブの `_id` はゴールデン
マスターで整数のため `doc_id` が数値 id も描画するようになり、
一覧からのジョブ削除が効く。検証: Frontend ゲート通過
（fmt、host／wasm32 両方の clippy --all-targets -D warnings、
ホストテスト 7→17件（コレクション毎の保持往復を含む）、
rustdoc -D warnings、wasm ビルド）、api-client ゲート通過
（fmt／clippy／test／doc）。実地未検証: この環境では稼働中
バックエンド相手のブラウザセッションが使えないため、描画と
保存フローはエディタロジックのテストと wasm ビルドで検証し、
UI を実際にクリックしての確認はしていない。

FE-05（ダッシュボード不足）はパッチ72（2026-12-11）で解決。
原典の3ダッシュボードを既存の読み取りのみで Frontend
画面として実装した（`frontend/src/dashboard.rs` の純粋
ロジック＋`app.rs` の画面、Dashboards ナビグループ）。
ネットワーク接続性: デバイス文書（承認／接続状態、
リンクモニタのインタフェース毎 `internetAccess` は報告が
ある場合に表示し、不明は不明と出す）＋トンネル一覧。
世界地図: デバイスの `coords`（`[緯度, 経度]`、fork の
登録既定値で裏取り）を30度経緯線付きの自己完結の
正距円筒座標プロットに描画。サードパーティのタイル
サービスは使わず、海岸線データセットも同梱していない
（このスライス内で妥当なサイズとクリーンなライセンスで
調達できなかったため）ので、正直な座標プロットであり、
UI にもその旨を明記。有効な座標の無いデバイスは
プロットの下に一覧し、決して省略しない。トラフィック
PPS/BPS: デバイス毎の保存統計系列
（`GET /api/devices/{id}/statistics`）をクライアント側で
集計（同一タイムスタンプは合算、120点へのバケット平均
ダウンサンプリング）し、nice number の軸スケーリングで
インライン SVG の受信／送信チャートに描画。バイト
レートは B/s と表示する（backend の `rx_bps`／`tx_bps`
はバイト毎秒。fork は `totalBytesPerSecond` として
集計している）。ヒーリング状態は表示しない。agent の
統計エントリに載るが backend の保存統計変換が保持
しないため API の読み取りには現れず、ダッシュボードの
ために backend 状態を発明する代わりにここに記録する。
api-client には実際に必要な2形状だけを追加した:
`Device.coords` と `DeviceStatistics` 行のレート
フィールド（ゴールデンマスターのスキーマは `status`
のみ宣言するが、実際に返る行は time／interface／
rx_bps／tx_bps／rx_pps／tx_pps を持ち、その形状は
`TunnelStatistics` の例が示している）。
検証: Frontend ゲート通過（fmt、host／wasm32 両方の
clippy --all-targets -D warnings、ホストテスト 17→27件
— 投影／座標検証、集計、ダウンサンプリング、軸
スケーリング、折れ線形状、レート／時刻整形、
internet-access 解析を含む）、api-client ゲート通過
（fmt／clippy／test／doc）。
実地未検証: 稼働中バックエンド相手のブラウザセッションが
この環境では使えないため、描画は純粋ロジックのテストと
wasm ビルドで検証し、UI を実際にクリックしての確認は
していない。

PP-07（リリースノート／互換表なし）はパッチ73（2026-12-11）で解決。
`CHANGELOG.md`（＋`.ja.md`）が Keep a Changelog 形式と項目規律
（観測可能な変更は同じパッチで1行追加、リリース項目は reflexion
版数・互換版数 6.5.1・golden master リビジョン・ピン留め版数・
アップグレード手順・変わった制限を明記、タグは `vX.Y.Z`）を
採用し、`[Unreleased]` にプレリリース状態をコンポーネント毎に
記録。`docs/compatibility.md`（＋`.ja.md`）が互換マトリクスで、
バージョニング方式（スタック全体で1つのロックステップ版数、
SemVer pre-1.0 読み、現在 `0.1.0` 未リリース、`1.0.0` は Phase 6
完了＋アップグレード経路に留保——本人レビュー前提で採用）、
aikonlee v6.5.1 ベースライン、対応プラットフォーム
（エッジは Ubuntu 26.04）、ピン留め版数（OP-05 の切替注記付き
VPP daily pin、FRR 10.5.x、zebra-rs 26.12.1、cradle-rs 1.1.10、
PostgreSQL/SQLite 形態）、検証状態付き制御／データプレーン
対応表、3水準の検証境界、登録簿へ戻す既知の制限の利用者向け
部分集合を持つ。主張は証拠の水準に留めた（原典 agent↔reflexion
backend は未実施、PostgreSQL 版数下限は未宣言、デスクトップは
コンパイル確認のみ）。README（＋`.ja.md`）のドキュメント表から
両方へリンク。リリース自体はまだ切られていない——初回を切って
タグを打つのは本人の行為で、従うべき手順ができたというのが
本パッチの内容。

PP-09（ドキュメント用スクリーンショット未整備）はパッチ74
（2026-12-11）で解決。意図的な撮影セットができた——
1440×900 統一ビューポートの12画面を `docs/images/` に置き、
`docs/user-guide.md`／`.ja.md`（§1.2、§3.1、§4）から alt
テキストとキャプション付きで参照する。管理フロントエンド
7枚（ログイン、組織サマリー、デバイス一覧、ダッシュボード
3画面＝ネットワーク接続性・世界地図・トラフィック
PPS/BPS、フィールド単位エディタでのパス選択ポリシー）と
agent ローカル UI 5枚（ログイン、Home、System Checker、
Troubleshoot、Advanced）。撮影対象はローカルデモスタック
（SQLite backend、フロントエンド wasm ビルド、agent
バイナリの `ui` モード）で、データは架空のもののみ——
7拠点エッジを持つ作り物の組織（TEST-NET-3／RFC1918
アドレス、都市の座標、保存統計系列、ハブ＆スポークの
トンネル、ML／QoS／ファイアウォールポリシー）。ガイドには
デモデータの撮影である旨を明記した。osaka-hq の agent は
UI 撮影前にデモ backend へ実際に登録・接続し、設定
version 3 を適用済み。他のデバイスは API 経由で登録し、
表示状態（接続、リンクモニタのインターネットアクセス、
トンネル、統計）はドキュメントとして投入した。そのため
サマリーのトンネルカウンタは 0 のままである（backend の
サマリーが固定値——投入不足ではなく実挙動を写している）。
撮影環境の正直な限界は画像にも見える: agent UI のホストは
この開発 VM（Ubuntu 24.04、systemd ユニット未導入のため
サービスピルは「not installed」、System Checker は
ディスク・hugepages・NIC 数で Failed／Warning 行を示し、
Troubleshoot のジャーナルは空）。道具は Chrome for
Testing headless shell を puppeteer-core で駆動。
フロントエンドのバンドルは、この環境の egress プロキシ
経由で `dx build` が esbuild を取得できなかったため
cargo＋wasm-bindgen で直接生成した。別リポジトリの
ドキュメントサイトは同じファイルを再利用できる（本パッチ
では変更していない）。今後の規約は、UI を変えるパッチで
該当画面を撮り直してセットを追随させること。

OP-06（秘密情報の本番運用なし）はパッチ76（2026-12-11）で
解決。本人の決定による fail-closed＋初回生成＋ローテーション
方式で、`backend/src/secrets.rs` が起動時（何かが待ち受ける前）に
両トークン秘密鍵を解決する。ローダは `configs.js` の双子のまま
（プレースホルダ既定値を維持）だが、明示設定されたキー
（オーバーレイ／環境変数）を追跡し、`Debug` 表示では秘密鍵の値を
伏せる。明示設定されたプレースホルダは現行スロットでも前任
スロットでも、変数名と対処を挙げて（値は決して出さず）起動を
拒否する。唯一の回避は専用フラグ
`ALLOW_DEVELOPMENT_SECRETS=true`（`NODE_ENV` は既定が
`development` のためこの意味を持たせていない）。未設定（または
空）の秘密鍵は初回起動時に OS の乱数生成器から生成（32バイト、
16進）し、SQLite データベースの隣の `reflexion-secrets.json` に
モード 0600 で永続化する（PostgreSQL 形態では作業ディレクトリ、
`REFLEXION_SECRETS_FILE` / `secretsFile` で変更可）。以後の起動は
読み戻す。優先順位は環境変数、JSON オーバーレイ、生成ファイル、
プレースホルダ（開発フラグ時のみ）で、環境変数は常にファイルに
勝ち、両方の秘密鍵が供給されていればファイルには読むことも
作ることもしないため管理 Ansible 経路は不変。そのプレースホルダ
assert も残す（あの経路では秘密鍵は vault 管理の設定であり、
デーモンが生成する状態ではないため。コメント／README に明記）。
group/other が読める秘密鍵ファイルは黙って締めずに起動を拒否
する（既に漏れた可能性があり、`chmod 600` とローテーションの
選択は運用者の判断）。壊れたファイルや空／プレースホルダ／
文字列でない項目も同様に拒否し、上書きはしない。作成は排他的
（`create_new`、0600）で、競合する初回起動同士が上書きし合う
ことはない。既存ファイルへの不足項目の追加は同ディレクトリの
一時ファイル＋rename で行い、未知の項目は保持する。
ローテーション: 前任キー用スロット
`USER_SECRET_KEY_PREVIOUS` / `DEVICE_SECRET_KEY_PREVIOUS`
（設定キー `userTokenSecretKeyPrevious` /
`deviceTokenSecretKeyPrevious`）。検証は現行または前任を受け付け
（`auth::verify_token_with_previous`、
`auth::verify_device_claims_with_previous` を `authenticate` と
登録トークン確認に配線）、署名は常に現行を使う。管理 Ansible には
`reflexion_user_secret_key_previous` /
`reflexion_device_secret_key_previous` を追加（設定時のみ描画、
プレースホルダは assert）し、README にローテーション節を置いた。
手順はユーザーガイド §1.1（日英）に両経路分を記載し、期間を
区切るトークン寿命の事実（ユーザーのリフレッシュトークンは既定
7日、デバイス登録トークンは失効しないため再発行／削除で期間を
縮める、登録済みデバイスはチャネルが保存トークンを比較するため
影響なし）と、漏洩時の近道（スロットを外し、再ログイン／再発行を
受け入れる）を含む。秘密鍵は決してログに出ない — 起動時の注記は
ファイル名と変数名のみ。検証: 両プレースホルダ拒否（環境変数と
オーバーレイ）、前任スロットのプレースホルダ拒否、開発フラグの
回避、生成＋再起動跨ぎの永続化＋0600 モード、環境変数のファイル
優先と両供給時のファイル無接触、緩い権限と壊れた／プレースホルダ
項目の上書きなし拒否、既定パスの導出、ローテーション（旧署名は
スロットありで検証でき無しで失敗、新規発行は現行のみで署名、両
系統）の backend ユニットテスト。Ansible は構文チェックと
前任スロット有無のテンプレート描画。**未検証: 本番ホストでの
起動はまだ無い — 本人の VM（秘密鍵は環境変数供給）での最初の
実再起動で、ファイルに触れない経路を確認すること**。

OP-07 のダウンロード配布半分（チェックサム付き配布なし）はパッチ77
（2026-12-12）で解決：`scripts/package-release.sh` が管理
（backend＋frontend バンドル）とエッジ（agent）の版数付き tarball
2点＋`SHA256SUMS` を作り、`.github/workflows/release.yml` が
`vX.Y.Z` タグで GitHub Release へ公開（来歴アテステーション付き、
dispatch ドライランあり）。ローカル通し検証済み。**未検証:
ワークフローの GitHub 上の実行はまだ無い — 初回タグまたは
dispatch 実行が本人の行為**。OP-07 自体は ISO／仮想アプライアンス
イメージへ縮小して未決のまま。

BE-05（SQLite 単体形態の運用・規模検証）はパッチ80
（2026-12-12）で解決。再実行可能な負荷ハーネス
（`backend/examples/load_harness.rs`、`--all-targets` で
コンパイルされテストゲートでは実行されない）が、各デバイスの
統計ドキュメントを保持上限1000件までシードし、保存検証付きの
同期30秒周期ポーリングラウンド、health／設定読み取り
ラウンド、運用者リーダ混合フェーズを掃引します。4 vCPU の
開発 VM で負荷生成器同居の実測（`docs/sqlite-standalone.ja.md`）：
250台は余裕（中央値9.7秒、混合15.8秒、エラー／欠落ゼロ）、
500台は取り込み単体で周期内（16.0秒）だが混合31.1秒で飽和の
始まり、500台超は未実測で、その閾値での PostgreSQL 移行指針を
明記しました。実測で見つけた欠陥3件も同パッチで制限／修正
しました：無制限の統計ドキュメント書き換え（修正前は同期
100台ラウンドで欠落、500台でメモリ枯渇。同時4件制限、busy
timeout 30秒、周期超過時のキャッチアップ抑止）、初回起動で
SQLite ファイルが作成されないこと、fork の `statsPollPeriod`
キーが効いていないこと。ストアは無ければファイルを作成し
WAL で動作します。ユーザーガイド5.5節（日英）にオンライン
バックアップ（`VACUUM INTO`、稼働中 WAL データベースの素の
コピーは禁止）、整合性チェック、復旧訓練、バックアップ範囲
としての秘密鍵ファイルを記載し、訓練はシード済みストア相手に
通し実行しました（稼働中オンラインバックアップ、チェック
サム＋整合性チェック、バックアップ後変更、復旧、ログインと
組織一覧でマーカー不在を確認）。管理 Ansible は SQLite 分岐で
`sqlite3` CLI を導入し、ユニットは `UMask=0077` を設定します。
主張しないもの：PostgreSQL 比較（実測 VM に PostgreSQL
サーバもコンテナランタイムも無く、ハーネスは対応しページに
明記）と、管理 Ansible の初回実地実行（OP-03 の残件）。
