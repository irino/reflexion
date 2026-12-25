# Phase 5 設計 — reflexion Edge（VPP+DPDK ベース）

作成: 2026-12-01。§5.31 の決定（初期ベースは現行 flexiEdge と同じ VPP+DPDK＋FRR）と §5.32 の調査結果（伝達は VPPSB tap-inject の後継である linux-cp）を受けた設計。実装は Phase 4 の agent crate（reflexion-agent）を土台にスライス単位で進める。

## 1. 目標と範囲

- 目標: Phase 4 の Rust agent が受け取る sync-device の設定一式を、実機の VPP／FRR／Linux に適用できるようにする。現行 flexiEdge（Python agent＋改造 VPP＋FRR）と管理面の互換を保ちつつ、agent を Rust 単一バイナリに置き換える。
- 対象外（今回の Phase 5 スコープ外）:
  - SRv6（2026-12-01 本人決定で先送り。zebra-rs の seg6／nexthop オブジェクト経路と linux-cp の変換範囲の検証は将来課題）
  - アプリケーション識別（当初は対象外。データプレーンの外＝agent 側の分類＋マーキングとして、§12.6 で設計・実装した（ED-11、パッチ64））
  - データプレーン選択式の他プレーン（kernel／cradle／VPP+AF_XDP）の実装。ただし変換層はプレーン差し替え可能な境界で切る（§4）

## 2. 稼働構成（Ubuntu 26.04）

| コンポーネント | 役割 | 備考 |
|---|---|---|
| VPP（FD.io 公式パッケージ、DPDK プラグイン） | データプレーン。物理 NIC を vfio-pci で占有 | 版数は着手時に固定する。linux-cp は 22.02 以降の標準プラグイン |
| linux-cp（VPP プラグイン: linux-cp＋linux-nl） | VPP インタフェースの Linux 鏡像化（tap）と、netlink 経路／アドレス／近隣の VPP への同期 | 従来の VPPSB tap-inject の上流後継（§5.32） |
| FRR | 制御プレーン（OSPF／BGP）。Linux 側でのみ動作し、経路はカーネル FIB 経由で linux-cp が VPP に写す | zebra-rs への差し替え可能（どちらも通常の netlink 市民であることを確認済み）。初期は現行互換の FRR |
| reflexion-agent | 管理チャネル（Phase 4 実装済み）＋本 Phase の適用層。systemd で常駐 | VPP の設定は binary API ではなく当面 vppctl のバッチ実行で統一する（監査・再現が容易で、従来 agent も vppctl を多用） |
| dnsmasq 等 | DHCP サーバ等の Linux 側サービス | tap（vppX）上で動かす。従来構成と同じ |

起動順と監督: systemd で vpp → frr → reflexion-agent の順。agent は VPP の異常終了を検知したら、保持する適用済み設定から VPP 設定を再投入する（従来 agent の watchdog＋_restore_vpp 相当）。

**実装状況の更新（2026-12-07、パッチ44 / ED-13）:** ウォッチドッグは agent crate の `watchdog` モジュールに実装した。原典との差異は監督の分担である: 原典は VPP プロセスの生死（pidof）を監視し、死んだら VPP 自体を止めて再起動し、派生状態 DB を掃除してから start-router を注入した。こちらではプロセス監督は systemd の担当（上記の起動順）なので、ウォッチドッグは VPP を起動も停止もしない。監視対象は **VPP API ソケット**（自前の接続で2秒毎に `sw_interface_dump` を引く）で、検知は2系統: (1) ソケットが応答をやめてから復帰したら再起動とみなす。(2) ソケットのポーリング間に収まる高速再起動と、デバイス再起動時に agent より先に VPP が空で上がった場合に備え、適用済みプランが作る agent 生成インタフェース（GRE／VXLAN トンネル、loop1 以降の loopback。VPP が起動時に作ることはない）が dump から全て消えていたら空起動とみなす。再投入は共有した sync エンジン経由の全件 sync（保存済みリクエスト集合を full sync で再適用。エンジンのターゲット Mutex がチャネル駆動の sync と直列化する）で行い、その時点の保存プランに収束する。ループ防止: 1エピソード最大5回、指数バックオフ（約6／10／20／40秒）、尽きたら失速して次の down→up 遷移まで再試行しない。状態機械は純粋関数化し、フェイクのプローブ／リストアで単体検証した。配線は `--target real` かつ VPP データプレーンのデーモン経路のみ（品質モニタと同じゲート。file ターゲットとカーネル／cradle では起動しない）。実 VPP の再起動に対する実地確認は ED-02／Phase 6 に残る。

## 3. 設定フロー

1. Backend が sync-device（params.requests = verb 配列）を送る。verb の並びは fork の規約に従う（routing data は static routes より前、等）。
2. agent の **変換層**（本 Phase で新設する `edge` モジュール）が requests 全体を **EdgePlan** に変換する。EdgePlan は「VPP CLI コマンド列」「FRR 設定テキスト」「Linux 側操作」「注記」の決定論的な並びで、副作用を持たない純粋変換にする（単体テストで golden 検証できることが狙い）。
3. **適用層**は Phase 4 のトランザクション規律を実機に拡張する: 候補プランをステージング（生成物ファイルとして保存）→ 検証（VPP はドライラン不可のため、構文検証は変換層のテストで担保し、実機ではコマンド単位の成否を収集）→ 活性化（vppctl バッチ、FRR は設定ファイル差し替え＋再読み込み）→ 失敗時は前世代の生成物を再適用してロールバック。
4. 経路（OSPF／BGP／静的）は agent が VPP に直接書かない。FRR 設定にだけ反映し、カーネル FIB → linux-cp → VPP FIB の経路で届かせる（従来方式の踏襲であり、§5.32 の結論）。

## 4. 変換層の設計（edge モジュール）

- 入力: `&[Value]`（requests 配列）。各要素は `{entity, message, params}`。
- 出力: `EdgePlan { vpp_cli: Vec<String>, frr_config: Vec<String>, notes: Vec<String> }`。
- 状態: 変換は sync 一式を単位に行い、dev_id → VPP インタフェース名／Linux tap 名（`vpp<N>`、従来の vppsb 命名を踏襲）の対応表を一式の中で構築する。N の割り当ては add-interface の出現順で決定的にする。
- 未対応 verb は握り潰さず `EdgeError::Unsupported(verb)` で失敗させる（黙って一部だけ適用される事故を防ぐ）。
- プレーン境界: EdgePlan の VPP 固有部分は vpp_cli に隔離し、FRR 設定と「経路は制御プレーンに寄せる」原則はプレーン非依存に保つ。将来 kernel／cradle プレーンを足すときは、vpp_cli の生成先を差し替える形にする。

## 5. verb 対応表とスライス計画

fork の deviceLogic verb（§5.30 で確定した一覧）を次の順で実装する。

| スライス | verb | 行き先 |
|---|---|---|
| 1（本スライス） | add-interface、add-ospf-interface、add-route、start-router、stop-router | VPP CLI（アドレス・状態・lcp ペア作成）、FRR（interface／router ospf／静的経路） |
| 2（完了、ikev2 を除く） | add-tunnel、modify-tunnel、remove-tunnel | VPP CLI（vxlan／ipsec／gre、ブリッジ2段構成は Python agent の実物レシピに準拠）、FRR（トンネルの OSPF は loopback の network 文＋point-to-point）。静的鍵（psk）と暗号化なし（none）を実装。**ikev2 は未実装**で、変換エラーにして明示する（VPP の ikev2 プロファイル方式が psk と大きく異なるため別スライスにする） |
| 3 | add-ospf、add-routing-bgp、add-routing-filter、add-routing-general | FRR |
| 4 | add-firewall-policy、add-lan-nat-policy | VPP CLI（ACL／NAT44） |
| 5 | add-qos-policy、add-qos-traffic-map、add-multilink-policy | VPP CLI＋agent 側リンク監視との連動 |
| 6 | add-dhcp-config、add-vrrp-group、add-switch、add-lte、add-vxlan-config | Linux サービス／VPP CLI（L2）／keepalived |

各スライスの合格条件: 変換層の golden テスト全通過＋既存ゲート（fmt／clippy／全テスト）。実機（VPP 稼働）での通し確認は Ubuntu 26.04 の実環境が用意できた時点でまとめて行う（Phase 6 扱い）。

## 6. linux-cp の使い方（要点）

- VPP の startup.conf で `linux-cp { lcp-addr }` 系の既定と `linux-nl` を有効化する。具体的な書式は採用する VPP の版で確定させる（着手時の固定版で検証）。
- インタフェースごとに agent が `lcp create <vpp-if> host-if vpp<N>` を発行し、Linux 側名を従来互換の vppX に揃える。アドレスは VPP 側に設定し、linux-cp が Linux 側へ複製する（従来の vppsb と同じ向き）。
- DHCP のインタフェースは例外: アドレスは Linux 側で取得し、linux-nl が VPP 側へ同期する向きになる。変換層では notes に明記し、アドレス設定コマンドを出さない。
- 経路の出所: linux-cp は netlink 経路の protocol で FIB ソースを分類する。FRR／zebra-rs とも proto=zebra で入れるため扱いは同一（§5.32）。

## 7. DPDK とインタフェースの前提

- 物理 NIC は VPP の startup.conf の dpdk セクション（pci デバイス列挙）で掴む。LTE／WiFi は DPDK 対象外で Linux 所有のままにし、tap で VPP に接続する（従来構成と同じ）。
- インタフェースの VPP 側の実体は起動時に決まるため、agent は起動後に `show interface` 相当で dev_id（PCI アドレス）→ VPP インタフェース名の対応を解決してから変換結果を適用する。変換層は PCI アドレスをキーに名前解決を外部（適用層）に委ねる形とし、プランには解決済み名を使う。

## 8. 版数の方針（2026-12-01 本人決定）と各コンポーネントの入手経路

方針: **Ubuntu 26.04 公式パッケージがあれば apt でそれを入れ、無ければそのソフトウェアの公式リポジトリから apt で入れられる版を入れる。**

| コンポーネント | 入手経路 | 備考 |
|---|---|---|
| FRR | Ubuntu 26.04 公式（`apt install frr`） | **10.5.1-1ubuntu4**（2026-12-01 本人確認） |
| DPDK | **VPP 同梱のものを使う**（2026-12-01 本人決定） | Ubuntu 26.04 公式にも 25.11.3 はあるが、VPP と DPDK は版の組み合わせ依存が強いため、FD.io パッケージ同梱の DPDK（vpp-plugin-dpdk）を使う方が安全という判断。ディストリ版 DPDK は VPP 用には使わない |
| VPP | Ubuntu 公式には無いため **FD.io 公式 apt リポジトリ（packagecloud fdio/master）** から | `apt install vpp vpp-plugin-core vpp-plugin-dpdk`。resolute 向けは master にのみあるため **master の daily を版数固定で使う**（2026-12-02 本人決定、下記）。27.02 正式リリース後は fdio/2702 へ切り替える |

### VPP の resolute 向けの状況と採用方針（2026-12-02 確定）

2026-12-02 に packagecloud の apt Release ファイルを repo×dist で直接確認した。resolute は **fdio/master にのみ存在**し（毎日更新される開発版スナップショット、27.02 向け）、安定系（release／2610／2606）には無い。questing は全リポジトリに無い。noble は全リポジトリにある。

これを受けて 2026-12-02 に本人が方針を変更した: **fdio/master の resolute 向け daily を、入れた日の版数を固定して使う**。master が resolute 向けにビルドされている以上、そのブランチから切られる 27.02 が resolute を正式サポートする可能性が高いという見立て。27.02 が正式リリースされたら apt の参照先を fdio/2702（安定系）に切り替える。

- 固定方法: apt で正確な版数を指定する（`vpp=<版数>` 等、パッケージ一式を同じスナップショットで揃える）。daily への自動追随はしない。上げる時は意図的に上げる。Edge 用 Ansible にこの固定を仕込む
- DPDK は従来どおり VPP 同梱のものを使う
- フォールバック: master daily が実機で使えない場合は、従来検討の A 案（noble 向け安定版 .deb を resolute で試す）／B 案（ソースビルド）／C 案（VPP だけ 24.04 側）に切り替える

## 9. DPDK／VPP のテストの考え方

- 変換層（本 Phase の実装）は golden テストで検証する。実パケットは流さない。
- VPP の機能確認は DPDK ハードウェアなしでも可能: startup.conf で `dpdk { no-pci }` とし、tap／af_packet インタフェースで設定投入と疎通のスモークテストを行う（コンテナ／VM で実施可能）。これは Phase 6 の実機結合の前段として位置づける。
- DPDK PMD そのものの検証（vfio-pci バインド、実 NIC での転送性能）は、対応 NIC のある実環境（本人の Ubuntu 26.04 環境）でのみ可能で、Phase 6 で行う。DPDK 自体の単体テストは上流の責務であり、本プロジェクトでは実行しない。

## 10. 未決事項

- ~~固定する VPP の版~~ → 決定済み（2026-12-02、§8／PLAN §5.43）: fdio/master の resolute 向け daily を版数固定（27.02-rc0~975-g84d995637）。
- ~~FRR の設定投入方法~~ → §11 で決定（原典どおり vtysh 逐次投入＋事前検証）。
- ~~zebra-rs への制御プレーン差し替え時期~~ → 決定・実装済み（2026-12-02、§11.7）: 差し替えではなく選択式にした（既定は FRR）。
- 実機検証環境（本人の WSL／実機／VM のどれを使うか）。

## 11. 適用層の設計（2026-12-02、原典 agent の実物調査に基づく）

本人の方針: まず原典の実装に合わせる。原典（flexiagent）の適用機構は以下のとおりだった（fwcfg_request_handler.py／fwcfg_database.py／fwfrr.py／fwutils.py／vpp_api.py で確認）。

- agent は適用済み設定の DB（cfg_db）を保持し、sync-device では希望設定との差分（追加／削除／変更）だけを抽出する。同一のものは無視。modify は「変更可能なパラメータのみ」なら modify コマンド化、「変更不可パラメータ」混じりなら remove＋add の対に置換、「影響のないパラメータのみ」なら DB 更新だけ。
- 既定は **smart sync**: 差分を1つの aggregated リクエストとして、VPP を止めずに適用する。失敗したら **full sync** に自動で落ちる。full sync は stop-router → 設定リセット → 全件適用 → start-router で、Backend が `type: "full-sync"` を付けた場合にも使う。
- トランザクション: aggregated 内の各リクエストは revert（逆操作）を登録し、途中で失敗したら実行済みを全て巻き戻す。巻き戻し自体が失敗したらルータを failed 状態にする。sync 経路では dont_revert_on_failure とし、復旧は full sync に任せる。
- VPP 適用: 公式 VPPApiClient（バイナリ API）でオブジェクト単位に逐次投入。通信断なし。再起動はしない。
- FRR 適用: 稼働中デーモンへ vtysh で逐次投入し、成功後に `write` でファイルへ永続化。生成コマンドは事前に `vtysh -f <tmp> -C` で検証する。失敗時は on_error_commands（逆コマンド）を実行して巻き戻す。一部の OSPF 変更だけ restart_frr が要る（例外扱い）。
- インタフェース同定: agent が割り当てた dev_id と sw_if_index の対応を保持し（store_assigned_dev_ids）、VPP 側の情報は API ダンプで得る。ホスト側の命名規則には依存しない。

reflexion の適用層もこれに合わせる。

1. **差分が基本、full sync はオプション＋自動フォールバック**。agent は最後に成功したリクエスト集合（適用済み状態）を保持し、sync-device では変換層で差分プランを作って差分だけを適用する。不一致時（smart sync 失敗、適用済み状態の喪失・破損、VPP の空起動検知）は full sync（全件再投入。VPP 稼働中の full sync は再投入のみで、原典のような stop/start は要否を実装時に見極める）。
2. **VPP はバイナリ API で逐次投入**（通信断なし）。現行プランの vpp_cli 行は人間の確認用・デバッグ用と位置づけ、実行経路は API 呼び出しにする。vpp_api セクションはそのまま API 呼び出しの列になる。API クライアントは、固定した VPP の .api.json から使う命令だけを自動生成する方式で作る（2026-12-02 本人決定。既存 crate は版が古く CRC が合わないため、そのままでは使えない）。通信の土管（UNIX ソケット）も薄く自作する。VPP の版を上げたら再生成して追随する。
3. **FRR は vtysh 逐次投入**。変換層の frr_config は vtysh のコマンド列として検証（`vtysh -C` 相当）→適用→`write` の順。frr.conf 差し替え案は採らない。
4. **失敗時はロールバックが基本**。差分適用では変更前プランが残るため、逆向きの差分がそのまま逆操作になる。巻き戻し失敗時は状態を failed として報告し、次の sync を full sync にする。
5. **名前解決は環境非依存に**。agent が作るもの（lcp の host-if 名、loopback、トンネル）は agent が命名して状態に記録する。物理インタフェースは VPP のインタフェースダンプ（sw_if_index／名前／dev_id の素性）と、適用時に記録した dev_id ↔ sw_if_index 対応で解決し、ホストのインタフェース名や命名規則には依存しない。

### 11.6 実装状況（2026-12-02）

エンジン部分は実装済み（agent crate の sync モジュール）。差分抽出（エンティティ単位＋プラン行単位）、smart／full の切替、ロールバックと failed 状態の永続化、増分 verb の畳み込みまで入り、物理適用は PlanTarget トレイトの seam に分離した。同梱の FileTarget は結果プランをファイルに保存する実装で、実物ターゲット（VPP バイナリ API の生成クライアント、vtysh 投入、host_config 適用）は Phase 6 と一体で入れる。名前解決は翻訳前に target へ問い合わせる形にした（add-interface 等は名前なしでは描画できないため）。

**実装状況の更新（2026-12-06、パッチ39 / ED-01）:** 汎用実 PlanTarget は実装済み（agent crate の `realtarget` モジュール）。セクション実行器は次のとおり: host_commands はカーネル系で最初に argv 実行（差分は逆操作化＋nft の flush-and-rebuild）、vpp_cli は vppctl で1行ずつ（出力のエラーマーカーで判定）、vpp_api は型付き操作へディスパッチ（ACL 系は fwabf トランスポートのバイナリ API 符号化を汎用化。nat44／ikev2／vrrp は生成クライアント待ちとして ED-03 のエラーを明示的に返す。multilink 行と `acl ml-*` は合成した MultilinkTarget が所有）、frr_config は `vtysh -f -C` 検証→`-c` 列の一括投入→成功後のみ `write`（差分の撤回は機械的な否定化）、zebra-rs は system_config＋routing_yaml を1文書に組んで `vtyctl apply --filename` し `show running-config` の読み戻しでトップレベル行の存在を検証、host_config は既定シンク `/etc/dhcp/dhcpd.conf` へ fsync+rename で書き単体が存在する場合のみ reload、FileTarget の保存は最後（物理適用が全て成功した時だけ記録が進む）。名前解決はプレースホルダ＜永続化した NameBook 記録＜実 `sw_interface_dump` の優先順位に汎用化した（ED-12 解決）。デーモンは `--target file|real`（既定 file）で選択し、Edge Ansible の agent ユニットは `--target real` を渡す。コード完成＋単体検証済み（フェイク seam による実行器・エンジン試験）であり、実 VM での実地実行は ED-02 に残る。

**実装状況の更新（2026-12-07、パッチ43 / ED-03）:** 生成クライアントの残りは agent crate の `vppgen` モジュールに実装した。方式は決定 B の範囲内（ピン版数 VPP の .api.json から使う命令だけ）で、生成はパッチ39の ACL 系と multilink クライアントが確立した形（.api.json 定義から手で起こした型付き符号化＋バイトフィクスチャで固定）とした。vendored api-gen は VPP プラグイン側の型生成用でありクライアント符号化には使えないため採らない。対象は nat44（`nat44_interface_add_del_feature`／`nat44_add_del_static_mapping`。1:1 形は STATIC|ADDR_ONLY）、vrrp（`vrrp_vr_add_del`→`vrrp_vr_start_stop`、原典の順序どおり）、ikev2（profile add/del、set_auth、set_id、set_ts、set_tunnel_interface、set_responder、set_ike/ esp_transforms、set_sa_lifetime、initiate_sa_init。変換テーブルは原典 fwtranslate の表をそのまま使う）。収束再適用のため、追加系は `ENTRY_ALREADY_EXISTS`（-116）を成功として扱う。原典との差異として確定した事項: (1) ikev2 の `replay-check`／IKE 寿命／`pfs` は fork 専用メッセージ（`ikev2_profile_replay_check_update`／`ikev2_set_ike_lifetime`／`ikev2_set_pfs`）であり上流 `ikev2.api.json` に存在しないため、警告ログを出して受理する（子 SA 寿命は上流の `ikev2_set_sa_lifetime` に jitter 10／handover 5 の原典定数で送る）。(2) `gateway` 行は上流の responder レコード（`ikev2_set_responder`）に写す。fork の `ikev2_profile_set_gateway`（peer トンネル向け next-hop 結合）に上流の対応形はない。(3) 証明書モードの auth データは原典どおりリモート証明書のファイルパス（`<state_dir>/ikev2/remote_certificate_<device-id>.pem`）で、ファイル自体の配置は ED-10 のまま。(4) **QoS と LAN-NAT 1:1 は上流 VPP に写像先がない**: QoS は原典が HQoS 機構（ピン版数ツリーに API 自体が無い）に依存し、LAN-NAT は fork 専用の `nat44_1to1_*` ACL アクションに依存する。したがって両系は「pending ED-03」ではなく fork 乖離を名指しする明示エラーを返すよう改め、写像方針（近似写像を設計するか、上流では非対応と宣言するか）は未決として ED-03 に残した。単体検証（符号化フィクスチャ＋文法パーサ＋変換テーブル）までで、実 VPP での実行は ED-02 に残る。

**実装状況の更新（2026-12-07、パッチ45 / ED-03 の LAN-NAT 半分を解決）:** LAN-NAT 1:1 は本人の決定により、上流 nat44 への近似写像でも VPP 本体へのパッチでもなく、multilink と同じモデルの自前 VPP プラグイン `edge/vpp-plugin-lannat/`（AGPL-3.0-or-later）で実装した。プラグインは ip4-unicast フィーチャアーク上に自前ノード `reflexion-lannat` を持ち、順序は原典どおり（ファイアウォールの後＝`acl-plugin-in-ip4-fa` の後、ルート検索＝`ip4-lookup` の前）。fork の符号化は再現しなかった: 上流の `acl_rule` にはアクション index を運ぶ `user_value` フィールド自体が無いため、プラグインが（送信元, 宛先）プレフィックス対→アクションの対応を内部に保持し、マッチ判定もプラグイン内で行う（アクション／マッチの分離と、ルール毎2アクション＝forward／return、return アクションの長さの癖を含む fork の意味論はそのまま再現）。API は fork の2メッセージに倣った自前名前空間 `reflexion_lannat_action_add_del`／`reflexion_lannat_attach_detach_match_acls`＋読み戻し用 dump 対で、agent 側は `vppgen` の型付き符号化と `realtarget` の `lan_nat_converge`（プランの src／dst 行をルールに組んで、プラグインの dump を真実として収束。ポリシー削除は空への収束で反映）が担う。検証はピン版数ツリー両方（26.06／27.02）での警告なしビルドと、抽出済み VPP でのライブ smoke（ロード、API 応答、投入→dump 読み戻しのバイト一致、detach＋全消去での空への収束、27.02 ではフィーチャアーク順序の実測）まで。パケット変換の実トラフィック検証は Phase 6（ED-02）。ED-03 に残るのは QoS の判断のみ。

**実装状況の更新（2026-12-08、パッチ47 / ED-03 の QoS 半分）:** §11.8 の推奨対処を本人が確認したため、QoS を「プラン全体を失敗させる明示エラー」から「分類＋マーキング＋ポリシングへ縮退して適用し、落ちた分を数えて注記する」へ移した。変換層: `add-qos-policy` の inbound-policer 行に `rx-kbps` を載せる（管理設定 `bandwidthMbps.rx` の導出値。帯域はリクエスト集合の事前走査で dev_id 単位に集めるため verb の順序に依存しない。無い場合は原典の既定 100 Mbps＝100,000 kbps で、その旨も注記する）。従来の「HQoS コア割当と帯域は applier が実行時導出」という注記は廃止し、代わりにスケジューリング行数と分類ポリサ attach 数を数えた縮退注記をプランに残す。実ターゲット: qos 行はセクション単位で収束する（`VppApiOps::qos_converge`、LAN-NAT と同じ規律で、プランに無いインタフェースの記録は撤去し、空プランは全撤去＝削除経路）。適用する側は原典自身の呼び出しの上流形である: egress map は `build_egress_map` と同じ構築（スロット `(class<<2)|importance` → traffic-map のキュー → そのキューの `dscp-rewrite`、row 3 のみ、`qos_egress_map_update`）＋ `qos_mark_enable_disable`（output_source=IP）、インタフェースポリサは `policer_add_del`（原典のパラメータそのまま: cir＝rx 帯域 kbps、cb＝100ms バースト・下限 128*2048、type は dict 未指定の 1R2C、conform=transmit、exceed/violate は API 既定の drop）＋ attach は上流の `policer_input`（fork の `ip4_policer_add_del` attach の上流形）、分類ポリサは `policer_add_del`（2R3C RFC 2698、cir＝rx×low％、eir＝rx×medium％、cb/eb は各レートのバースト、全アクション transmit、color_aware は原典 dict どおり未設定）。分類ポリサの attach（fork の `classifier_acls_set_interface_policer`）は上流に同名義の受け口が無い（上流の `policer_classify_set_interface` は分類テーブル index の設定であってポリサ名を取らない）ため、ポリサ本体だけを作り、attach は変換層の注記で数えて開示する。アウトバウンドのスケジューリング（subport/pipe 階層、limit-percent の予約としての意味、weight）は上流に egress スケジューラ自体が無いため落とし、変換層が outbound-queue 行の数を数えて注記する（ポリサによる上限化は分類ポリサではなくインタフェースポリサの cir が担う範囲に留まる）。収束は記録ベース（ProdVppApiOps 内の記録、ACL tags と同じ規律）: inbound パラメータが変わったポリサは detach→削除→再追加で付け替え、egress map は id を保持して update、プランから消えたインタフェースは mark 無効化＋policer_input 解除＋ポリサ削除＋map 削除で撤去する。単体検証（vppgen の符号化フィクスチャ＋egress map 構築テスト、変換層の rx-kbps／注記テスト、seam の収束・グルーピングテスト）までで、実 VPP での実行は ED-02 に残る。ED-03 に残るのは IKEv2 の replay 窓の CLI 行（パッチ48）のみ。

**実装状況の更新（2026-12-08、パッチ48 / ED-03 の replay 窓）:** §11.8 の所見 (1) と推奨対処に基づき、IKEv2 の anti-replay 窓を変換層→プランの経路で設定する。変換層は replay-check を出すプロファイルについて vpp_cli 行 `set ikev2 profile <name> anti-replay-window 512` を出す（512 は原典の 448 の直近の 2 の冪で、選択はプランの注記にも開示する）。順序付けは実ターゲット側の文書化された特例で解く: 適用は従来どおり vpp_cli 節を vpp_api 節の前に実行するが、anti-replay-window の形をした行だけを分離して API 節の後に回す（プロファイルはその節のバイナリ API が作るため、素朴に CLI 節へ出すと作成前に走ってしまう）。ライフサイクルへの紐付け: 窓行はプロファイルと一緒にプランに現れ一緒に消えるため、結果プランにプロファイルが無ければ行自体が無く、削除経路は自然に安全である。さらに、同じプランの API 節に `ikev2 profile del <name>` があるプロファイルについては窓行を一切実行しない（同一集合内での add→remove の端ケースでも、消えたプロファイルへ窓を設定しない）。ike_lifetime／pfs の警告付き受理はパッチ46で修正した文言のまま維持し、replay-check のジャーナル注記は窓が CLI 行で運ばれる旨に合わせて更新した。単体検証（変換層の行と注記、実ターゲットの分離述語・CLI/API をまたぐ順序・両削除経路）までで、実 VPP での実行は ED-02 に残る。これで ED-03 は閉じ、残存制限（outbound 階層スケジューリング不可、IKE 寿命の概念なし、PFS の主導不可）は台帳の解決済み付録に記録する。

### 11.7 制御プレーンの選択（2026-12-02 実装）

FRR 前提だった変換層に ControlPlane（Frr／ZebraRs）を入れ、選択式にした。zebra-rs 向けは routing_yaml セクションに YAML（vtyctl apply 形式）を出す。形式は zebra-rs 本家の BDD フィクスチャで裏取りし、確認できないノブは注記に落とす。プランは plane を保持し、sync エンジンは plane 変更を検知して full sync を強制する。agent は --plane、Edge Ansible は edge_control_plane 変数で選ぶ。実機照合は Phase 6。

### 11.8 ED-03 残件の調査と対処方針（2026-12-08、パッチ46）

ED-03 に残った2件（IKEv2 の fork 専用3設定、QoS／HQoS）について、推測ではなく実物で裏を取った結果と、対処の推奨を記録する。本節では挙動は変更しない（推奨は本人の確認待ち）。ただし調査で事実誤認が判明した agent の警告文言だけは本パッチで直した（下記）。

#### IKEv2: 上流ソースでの裏取り

裏取り対象はピン版数そのもの（`27.02-rc0~975-g84d995637` ＝ FDio/vpp commit `84d995637c1db026c7095730933af8dbe27263f2`、2026-12-01）の `src/plugins/ikev2/` と `src/vnet/ipsec/ipsec_sa.c`。結論は3件でバラバラであり、「3件とも上流の既定動作に落ちる」という従来のまとめ方は正確ではなかった。

**(1) replay-check: 無効になるのではなく常時有効。** 原典は全プロファイルに `enable=True`＋窓長 448 を送る（`fwtranslate_add_tunnel.py:33, 1165` の `ikev2_profile_replay_check_update`）。上流は IKE で作る子 SA のインストール時に `IPSEC_SA_FLAG_USE_ANTI_REPLAY` を無条件で立てる（`ikev2_create_tunnel_interface`、ikev2.c:2665）。窓サイズはプロファイルの `anti_replay_window_size`（プロファイル生成時に 0 初期化、ikev2.c:5040）から来て、`ipsec_sa_add_and_lock` が「フラグあり＆窓＞64 なら 2 の冪へ正規化、それ以外は 64」に丸める（ipsec_sa.c:900-904）。つまり上流の既定は「リプレイ対策 ON・窓 64」であり、原典との差は窓の大きさだけになる。しかも 448 は 2 の冪ではないため上流では厳密には表現できず、最も近いのは 256／512。窓の設定手段は上流にもあるが、バイナリ API ではなく CLI のみ（`set ikev2 profile … anti-replay-window`、ikev2.c:5400／ikev2_cli.c:581, 648。ピン版数の `ikev2.api.json` に該当メッセージは無い）。reflexion の実ターゲットは vpp_cli 実行器を持つため、変換層が CLI 行を出せば窓は設定可能である（パッチ48で実装。下記の推奨対処と §11.6 のパッチ48更新を参照）。
→ 従来の agent 警告「the profile is applied without it」は誤りだったため、本パッチで文言を修正した（受理＋注記の挙動自体は不変）。

**(2) IKE SA 寿命（ike_lifetime）: 上流に概念自体が無い。** プロファイルの寿命フィールドは子 SA 用のみ（lifetime／jitter／handover／maxdata、`ikev2_set_profile_sa_lifetime`、ikev2.c:5378）で、IKE SA 用の設定は API・CLI（`set ikev2 profile` のキーワード一式、ikev2_cli.c:600-655）・startup config のいずれにも無い。自発的な再鍵も子 SA だけが対象で（期限切れ走査 ikev2.c:6080、開始点は sa_init／delete／rekey_child のみ、ikev2.c:5474, 5752, 5785, 5863）、IKE SA の rekey は相手主導に応答するだけである。原典はトンネル毎の `ike_lifetime`（管理設定由来。変換層のフィクスチャでは 86400）を fork の `ikev2_set_ike_lifetime` で送る。乖離の影響: IKE SA の寿命は相手側のスケジュールに委ねられる。子 SA は自前の寿命で回り続けるため鍵の露出は子側で区切られるが、IKE SA の鍵そのものは無期限に年を取る（相互接続の問題ではなく、鍵管理ポリシーの差）。

**(3) pfs: initiator としては構造的に表現不可、responder としては相手主導で成立する。** 原典の ESP 変換集合にも DH は含まれず（`esp_tr` は crypto／integ／esn のみ、fwtranslate:1349）、PFS は独立した真偽値 `ikev2_set_pfs`（同:1407）である。上流のプロファイルの ESP 変換集合（`ikev2_transforms_set esp_ts`）にも DH フィールドは無く、`ikev2_set_profile_esp_transforms` は crypto／integ／鍵長のみ（ikev2.c:5282）。initiator の提案構築 `ikev2_set_initiator_proposals` は DH 変換を `is_ike` のときだけ付ける（ikev2.c:4674）ため、esp_ts から作る子 SA 提案（ikev2.c:5558）は KE ペイロードを決して運ばない。したがって「変換集合に DH を載せて PFS を表す」という代替は存在しない。一方で ESP 提案の検証では DH は任意変換として受理され（`ikev2_select_proposal`、ikev2.c:260-264）、responder の rekey 処理は相手提案に DH があれば KE を実行する（`ikev2_process_create_child_sa_rekey`、ikev2.c:1605, 1621, 1645）。つまり相手（原典 flexiWAN や PFS を要求するゲートウェイ）が主導すれば PFS は成立し、失われるのは自ら主導・強制する能力だけである。
→ agent の pfs 警告も「PFS が起きない」と読める文言だったため、相手主導では成立する旨に修正した。

**構造的な代替（実装ではなく位置づけの記録）:**

- **WireGuard**: ピン版数ツリーに上流 WireGuard プラグインが同梱されている（`wireguard_plugin.so`）。WireGuard では前方秘匿性もリプレイ対策もプロトコル内在で、設定項目自体が無いため、3件の乖離は概念ごと消える。ただし使えるのは reflexion 同士（または WireGuard 対応先）のトンネルだけで、外部 IPsec ゲートウェイとの相互接続には IPsec が残る。
- **Kernel プレーン＋strongSwan（ED-10）**: カーネル XFRM＋strongSwan なら3件とも設定可能である（IKE 寿命＝rekey 系の設定、リプレイ窓＝replay_window、PFS＝ESP 提案への DH グループ含有）。厳密な IKE 制御が要る配置では VPP プレーンの IKEv2 ではなくこちらを選ぶ、という配置判断の材料にする。

**推奨対処（IKEv2、2026-12-08 本人確認済み・パッチ48で実装）:** 現行の「警告して受理」を基本として維持する。根拠: (1) replay-check は実質的に既定 ON で、乖離は窓サイズだけ。(2) IKE 寿命と PFS は失っても相互接続は壊れず、影響は鍵管理ポリシーの範囲に留まる。(3) 3件とも相手主導または別プレーンで回復する経路がある。replay 窓は変換層が vpp_cli 行（`set ikev2 profile <name> anti-replay-window 512`、448 の直近の 2 の冪）を出し、実ターゲットがバイナリ API によるプロファイル作成の後に回して実行する（プロファイルのライフサイクルに紐付けられ、同じプランで削除されるプロファイルには行を実行しない。詳細は §11.6 のパッチ48更新）。IKE 寿命と PFS の警告文言は「上流の挙動を名指しする」形にパッチ46で寄せた（寿命＝相手主導に委ねられる、PFS＝主導不可・応答可）。

#### QoS／HQoS: 上流プリミティブで再現できる範囲

プランが運ぶ QoS の表面（変換層の `qos traffic-map`／`qos policy` 行）は4要素＋実行時導出に分解できる。

| 要素 | 原典の実装 | 上流での再現 |
|---|---|---|
| 分類（traffic-map: class×importance→queue） | traffic identification＋分類器がメタデータへ | 可: classify テーブル＋`qos_record`／`qos_store`（`qos.api` はピン版数に実在）で同等のメタデータを付けられる。原典自身も `qos_egress_map_update` 等の上流メッセージを使う |
| DSCP 書き換え（queue 毎の dscp-rewrite） | qos-mark＋egress map | 可: `qos_mark_enable_disable`＋`qos_egress_map_update`（上流） |
| inbound ポリシング（high／medium／low の帯域％閾値、重要度で落とす） | `policer_add_del`（上流）＋fork 補助（`classifier_acls_*`／`ip4_policer_*`。ピン版数ツリーに無いことを確認） | 機能として可: `policer_add_del`（2R3C・color-aware）＋`policer_classify_set_interface`／`policer_input`（上流 classify.api／policer.api）。閾値はインタフェース帯域×％で、帯域自体は原典でも実行時導出 |
| outbound スケジューリング（realtime の limit-percent、他キューの weight、トンネル＝pipe／サブ IF＝subport の階層） | HQoS（DPDK rte_sched、専用コア） | 不可: 上流 VPP に egress スケジューラ自体が無い。代替は下記 |
| 実行時導出（HQoS コア割当、subport／pipe 数の確保、帯域→スケジューラ定数、不足時の VPP 再起動） | fwqos／startup.conf | HQoS 前提の部分は消滅する。ポリサ代替に要るのはインタフェース帯域だけ（管理設定の `bandwidthMbps`、原典 fwqos の導出と同じ入力） |

**outbound の代替と限界:**

- **ポリサで上限化**（`policer_output`、または分類で分けたクラス別ポリサ）: limit-percent は「上限」として落下型で強制できる。ただしポリシングはスケジューリングではない。キューイングが無く、空き帯域の融通（weight の意味）も最低帯域の保証も無く、輻輳時に realtime を優先するのではなく上限超過分を落とすだけである。
- **DSCP を正しく付けて下流に委ねる**: 分類と書き換えが再現できる以上、スケジューリング可能な下流（キャリア側 PE、カーネルプレーンの tc 等）があればクラスは伝わる。
- **Kernel プレーンの tc HTB**: 階層・レート・重みの完全な等価物はカーネル側にある。ただし tc 写像は ED-07 の独立した設計項目であり、ここでは設計しない（相互参照のみ）。
- **カーネル tc ホップ経由のスケジューリング（提案のみ、ED-18）**: WAN ポートを DPDK に bind せずカーネル所有のままにし、VPP からは tap インタフェース越しに届けて、物理 WAN netdev 上の tc HTB で送出スケジューリングする案（分類は VPP 側が既に書く DSCP マーク、HTB クラスが subport／pipe の代わり）。重さはポリサ上限化と HQoS 再移植の中間 — VPP フォークは不要だが、そのポートは DPDK 高速経路を外れスループット上限がカーネル＋tap のレートになり、Ansible／ウォッチドッグの管理対象ホップも増える。2026-12-08 の本人提案として台帳 ED-18 に記録したのみで、未設計。変種の確認（2026-12-08）: AF-XDP の送信はカーネル qdisc を迂回するため、WAN を AF-XDP にするだけでは tc は VPP の送出に効かない。LAN を DPDK に残せる変種は2つある —(a) WAN を VPP の af-packet インタフェースにする（送信がカーネルの dev_queue_xmit 経路を通るため、ホスト netdev 上の tc HTB がそのまま効く。速度は af-packet 級で、WAN 回線速度が天井の配置では十分）、(b) AF-XDP を受信専用に保ち、送出を tap→カーネルブリッジ→WAN netdev に逃がす（tc は送出側。高速受信は保てるがトポロジが大幅に複雑になる）。いずれも提案への注記であり、設計ではない。本人は変種 (a) を現時点の本命候補と指定した（2026-12-08。(b) はフォールバックとして記録を残す。ED-18 のステータスは提案・未設計のまま）。

**HQoS 再移植（検討済み・見送りとして記録）:** 出自は上流 VPP 20.01 までの公開コード（DPDK プラグイン内、rte_sched ベース）で、Meta Terragraph が新しい VPP に HQoS スケジューラを戻すパッチ系列を公開している前例もある。ただしスケジューラは DPDK デバイスの送信経路を握る必要があるためプラグイン化できず、DPDK プラグインへの手術＋自前ビルドの保守になる。上流が削除した理由自体が rte_sched の版数追随負担であり（vpp-dev でのメンテナ回答でも復活予定なし）、ピン版数バイナリを使う調達方針（§8）とも衝突する。VPP プレーンでスケジューリングが必須になる配置が具体化するまで再検討しない。

**推奨対処（QoS、2026-12-08 本人確認済み・パッチ47で実装）:** 「プラン全体を失敗させる現行の明示エラー」から、「分類＋マーキング＋ポリシングへ縮退して適用し、落ちた行を数えて注記する（カーネルプレーンの notes-only と同じ規律で、黙って落とさない）」へ移す。根拠: (1) 現行では QoS ポリシーを持つデバイスは実ターゲットで設定が一切適用されず、部分的な QoS より厳密に悪い。(2) 再現できる側（分類・DSCP・inbound 制御）は実配置で使われる中心部分であり、失うのは持続的な輻輳時の egress スケジューリングに限られる。(3) 縮退は行単位で数えて開示すれば、黙った乖離にはならない。実装の詳細（rx-kbps の導出、分類ポリサ attach の扱い、記録ベースの収束）は §11.6 のパッチ47更新を参照。なお inbound ポリシングの行で「上流 classify.api／policer.api」としたうち、`policer_classify_set_interface` は分類テーブル index の設定であって fork の `classifier_acls_set_interface_policer`（ポリサ名で attach）とは同名義ではない、という精密化もパッチ47で確定した。

#### 判断を変える条件

- WireGuard トンネルの採用（IKEv2 の3件はそのトンネルについて消滅する）
- ED-10（Kernel プレーンの IKE デーモン統合）の実装（厳密な IKE 制御の受け皿ができる）
- ED-07（tc 写像）の設計・実装（Kernel／Cradle プレーンで QoS の完全な等価が得られる。2026-12-08 の本人決定により、tc HTB による QoS 階層スケジューリングは「非 VPP+DPDK プレーン向けの原典 HQoS の指定等価物」として ED-07 の範囲に明示的に含まれる。VPP+AF-XDP プレーンは VPP 側のパッチ47の縮退を共有する）
- VPP プレーンでの egress スケジューリングを必須とする配置の具体化（HQoS 再移植の再検討条件であり、ED-18＝カーネル tc ホップ案の設計開始条件でもある）
- ED-18 変種 (a)（WAN af-packet＋tc HTB、LAN は DPDK）は本人の指示（2026-12-13）で具体配置に先行して設計した: `ed18-wan-af-packet-tc-design.md`（日英）。設計のみで実装は本人の go-ahead と判断点 D1–D9 の決定待ち。HQoS 再移植の見送り判断は不変
- 上流 VPP の変化（anti-replay 窓の API 化、ESP 変換集合への DH 追加など。窓の CLI 設定が比較的最近の上流作業であることからも、この領域は動いている）

## 12. データプレーンの選択（2026-12-03、本人決定・実装）

制御プレーンに zebra-rs を選んだ場合のデータプレーンは4種とする
（Kernel／Cradle-rs／VPP+AF-XDP／VPP+DPDK）。性能の根拠と実測値は
phase5-dataplane-performance.md に集約した。要点は、実 NIC では
VPP+DPDK が最速、仮想 NIC では天井がホスト側（vhost）に移って
方式差が縮むこと。

実装（agent crate の edge／sync／main と Edge Ansible）:

- 変換層に DataPlane（Kernel／Cradle／VppAfXdp／VppDpdk、既定は
  VppDpdk）を導入し、EdgePlan は dataplane と system_config
  （zebra-rs のシステムレベル YAML）を保持する。旧 applied.json
  とは serde 既定値で互換。
- Kernel／Cradle では VPP セクションを生成しない。インタフェースの
  アドレス、トンネル、NAT、ファイアウォールは host_commands
  セクションの host コマンド（`ip`／`ip xfrm`／`nft`）で表し、
  QoS は同じセクションの `tc` コマンドで表す（§12.3、パッチ60）。
  multilink は Kernel では経路レベルの操舵として描画し（§12.3、
  パッチ61）、Cradle では生成されなかった行数を数えて注記に
  明示し、黙って落とさない。
- Cradle は zebra-rs 専用。system_config に `system: {ebpf:
  {enabled: true}}` とインタフェース毎の `ebpf: {enabled: true}`
  を出す（形は zebra-rs の BDD フィクスチャ cradle_spawn で裏取り）。
  FRR と組み合わせると注記に落とし、CLI はエラーで弾く。
  verb ごとの形（ネイティブ／ハイブリッド／注記）は §12.4
  （パッチ62 / ED-08）で確定した。
- VPP+AF-XDP と VPP+DPDK のプランは同一で、差はホスト側にある
  （Ansible の startup.conf と AF_XDP インタフェース作成）。
- sync エンジンは plane／dataplane の変更を検知して full sync を
  強制する。agent は run／plan とも --dataplane を受ける。
- Edge Ansible は edge_dataplane 変数で切替。VPP の導入は VPP
  系プレーンのときだけ。zebra-rs と cradle はプロジェクトの apt
  リポジトリから版数固定で入れる（§12.2）。AF_XDP のインタフェース
  は edge_af_xdp_interfaces で指定し、VPP の startup-config から
  作成する。

### 12.1 カーネル系データプレーンの変換（2026-12-03 追加）

- EdgePlan に host_commands セクションを新設した（serde 既定値で
  旧 applied.json と互換）。host_config はホストサービスのファイル
  本文（DHCP 等）専用に戻した。sync エンジンの差分・描画にも
  host_commands を含める。
- インタフェース名: カーネル系には linux-cp ペアが無いため、
  ルーティングデーモンから見える名前は解決済みの実名である。
  add-interface はカーネル系で host_name を解決名に一致させる
  （VPP 系では従来どおり vpp<N> を採番）。これで FRR／zebra の
  インタフェースブロック、OSPF、nftables の参照名が実名に揃う。
- トンネル: VPP の「ルーティング用 loopback＋IPsec 保護 GRE＋
  内部 loopback 対＋VXLAN」の積み重ねは、カーネルでは素直な
  デバイスに畳む。暗号化なしは VXLAN デバイス（fwvx<id>）に
  ルーティングアドレスを直接載せる。PSK は GRE デバイス
  （fwg<id>）＋静的 xfrm SA（local-sa が入方向、remote-sa が
  出方向、GRE への xfrm ポリシー）。暗号・完全性アルゴリズムは
  VPP 名から xfrm 名へ写像し、写像できないものはエラーにする。
  OSPF／BGP のフックは VPP 経路と共有しデバイス名を対象にする。
  VXLAN の L2 輸送セグメントは GRE の L3 リンクに畳まれる
  （注記に明示）。ikev2 はユーザ空間の IKE デーモン
  （strongSwan）が担い、GRE デバイス＋swanctl 設定として
  描画する（§12.5、パッチ63）。
- NAT／ファイアウォール: nftables の単一テーブル `ip reflexion`
  に寄せる。NAT チェーン（prerouting／postrouting）で LAN NAT の
  1:1 変換、ポートフォワード（DNAT＋フォワード許可）、1:1 NAT を
  表現する。フィルタは forward／input の2チェーンで、確立済み
  通信の許可を先頭に置き、アウトバウンド規則は LAN 側の
  iifname、インバウンド規則は WAN 側の iifname で照合し、最後に
  WAN からの未照合通信を forward／input 両方で drop する
  （原典のインバウンド deny-all 終端に相当）。アプリ分類ルールは
  VPP 経路と同様に注記へ落とす。
- 本節の未対応は解消済み: ikev2 の IKE デーモン連携は
  §12.5（パッチ63）、QoS の tc 写像と multilink のカーネル
  形態は §12.3（パッチ60／61）で実装済み（Cradle の
  multilink は §12.3 の理由で注記のまま、ED-08）。

### 12.2 zebra-rs の配布形態（2026-12-03 確認）

- zebra-rs の GitHub releases に .deb アセットは無い。公式
  install.sh が張るのは、zebra-rs.github.io リポジトリの
  releases を置き場にした平坦な apt リポジトリ（タグ
  apt-<codename>、deb822 形式、鍵は zebra.rs/apt の keyring）。
  cradle-rs も同一リポジトリで配布される。
- Edge Ansible はこの方式に追随し、keyring＋deb822 ソースを
  置いて zebra-rs／cradle-rs を版数固定で apt 導入する方式に
  変更した（従来の .deb 直リンク方式は誤りだったため置換）。
- 2026-12-03 に Ubuntu 26.04 コンテナで実証した。同リポジトリの
  収録版数は zebra-rs 26.12.1／cradle-rs 1.1.10（zebra-rs は
  cradle-rs >= 1.1.10 を Recommends）。パッケージ同梱の systemd
  ユニットでデーモンが起動し、変換層の YAML（静的経路）は
  `vtyctl apply --filename <file>` で受理され（成功時に "applied"
  と表示）、`vtyctl vtysh -c 'show running-config'` で読み戻せる
  ことを確認した。実物 PlanTarget の zebra-rs 投入はこの形式で
  行い、apply の終了コードだけに頼らず読み戻しで検証する。
  なお、このサンドボックスの apt はプロキシ経由のリダイレクト
  処理で同リポジトリを取得できないため、検証では .deb を直接
  取得して導入した（実 VM での apt 通し確認は Phase 6 の残件）。

残件（Phase 6）: 各セクションの実物 PlanTarget（VPP バイナリ
API、vtysh、vtyctl apply、host コマンドの実行）と実機での
速度確認。ikev2 の IKE デーモン連携は §12.5（パッチ63）で
実装済みで、実デーモンでの交渉確認だけが ED-02 に残る。
カーネル系の QoS 表現と
multilink 操舵は §12.3（パッチ60／61）で実装済みだが、その
実トラフィックでの挙動確認も Phase 6 側に残る。

### 12.3 カーネル系データプレーンの QoS（tc 写像）と multilink（2026-12-09、パッチ60・61 / ED-07）

#### QoS: tc HTB への写像（実装済み）

2026-12-08 の本人決定（tc HTB による QoS 階層スケジューリングを
非 VPP+DPDK プレーンにおける原典 HQoS の指定等価物とする）に
基づき、Kernel／Cradle プレーンの QoS を host_commands の `tc`
コマンド列として描画する。対象は変換層の既存 QoS モデル
（パッチ43／47 が VPP プレーン向けに扱うものと同一）で、要素
ごとの写像は次のとおり。

| モデル要素 | tc 写像 |
|---|---|
| egress スケジューリング（WAN インタフェース毎） | HTB ツリー。ルートクラス 1:1 がポート（rate＝ceil＝TX 帯域）、その下に5キュー分のリーフクラス 1:10〜1:14（固定順: realtime／controlSignaling／primeSelect／standardSelect／bestEffort。添字がそのまま HTB の prio で、realtime が最初にサービスされる） |
| realtimeQueue の limit-percent | rate＝ceil＝TX×limit％（保証と上限を兼ねる。原典スケジューラで realtime トラフィッククラスのレートがパイプレートの limit％ であり、かつ厳密優先であることの写し）。limit が無い（変換層の欠落時既定 0）場合は上限なし（ポートレート）で描画し注記する（原典自身の「制限なし」値は 100 で、その巻き戻し経路が使っている） |
| データキューの weight（WRR） | rate＝TX×weight／Σweight（重みの比率による保証）、ceil＝TX（空き帯域の借用可）。重みが全て 0 の場合は重みが何も表していないため、設定済みデータキューで等分する。rate の下限は 1 kbit（HTB に rate 0 のクラスは無いため、表現可能な最小の取り分とする） |
| 分類（キュー選択） | egress フィルタ（u32、`match ip dsfield <値> 0xfc`）。キーはパケットの DSCP で、キューの dscp-rewrite 値がそのまま分類キーになる（DiffServ エッジとして自己整合する）。原典の分類メタデータ（サービスクラス×重要度）はカーネルでは読む者がいないため、トラフィックマップは行数を数えて注記に落とす（ED-11）。複数キューが同じ DSCP を持つ場合は固定順で最初のキューにだけ分類され、影になるキューは数えて注記する |
| DSCP マーキング（dscp-rewrite） | 分類フィルタの `action pedit ex munge ip dsfield set <codepoint << 2> retain 0xfc pipe action csum ip4h`（ECN ビットは保持、IP ヘッダチェックサム再計算付き）。tc-pedit(8) の DSCP 例の形式で、`retain` は set 値が書くビット（DSCP ビット）を名指しする。旧形式 `set <codepoint> retain 0x3` は ECN ビットだけを書き換えてチェックサムを壊した（F35、第9弾 P6-07c、パッチ131で修正） |
| inbound ポリシング（インタフェースポリサ） | ingress qdisc（ffff:）＋全体フィルタの police（rate＝RX 帯域、burst は原典の規則＝レートの100ms分・下限 128×2048 バイト、超過は drop）。パッチ47 が VPP にプログラムするインタフェースポリサ（1R2C、cir＝RX 全量、conform=transmit／exceed・violate=drop）の写し |
| inbound 分類ポリサ（重要度別 high／medium／low 閾値） | **写像なし・数えて注記**。原典ではレート帯域で色を付け、色に基づく drop 判定を重要度で変える仕組みだが、重要度は分類器のメタデータであってパケットのフィールドではないため、カーネル側に消費者がいない（VPP 側でも attach が数えて落とされるのと同じ理由。ED-11） |
| トラフィックマップ（class×importance→queue） | **写像なし・数えて注記**（上記のとおり ED-11 のメタデータ） |

構造上の注記（数える縮退ではない）: HQoS の subport／pipe 階層は
原典スケジューラの実行時構造であり、ポリシーの内容ではない。
backend の QoS ポリシーモデルが運ぶスケジューリングは
（ポリシー、WAN インタフェース）単位のキュー設定だけであり、
サブインタフェース単位・トンネル単位のパラメータは存在しない。
したがってツリーは「ポート→キュー」の2階層に畳まれる
（パッチ43／47 の VPP 形態も同じ平坦化をしている: egress map と
ポリサはインタフェース単位）。トンネルを抜けるトラフィックは
WAN インタフェースのキュー集合を共有し、ポリシーが表現する
保証はポリシーが表現する粒度で保たれる。

その他の規律:

- 帯域の基礎は `bandwidthMbps`（TX がツリー、RX がポリサ）。
  無い方向は原典の既定 100 Mbps で、その旨を注記する
  （VPP 形態の開示と同じ）。
- 1インタフェースに HTB ルートは1つだけ。同じインタフェースを
  名指す2つ目のポリシーは描画せず数えて注記する（backend は
  デバイスに QoS ポリシーを1つ割り当てる。モデルに合成規則は
  無い）。
- 未知の DSCP タグは変換エラー（VPP 形態では applier が上げる。
  タグ表は原典の `fwqos.DSCP_MAP` で、`vppgen::qos_dscp_value`
  を共用）。
- 対象は IPv4（VPP 形態の `qos_mark` も output_source=IP で
  IPv4 のみ）。IPv6 は HTB のデフォルトクラスに落ちる。
- デフォルトクラスは bestEffortQueue（原典もデフォルトキュー
  として使う）。ポリシーが設定していない場合は固定順で最後の
  設定済みキュー。
- 適用側の収束: tc 行は nft 行と同じ「再構築管理」行とする。
  delta で tc 行が1行でも増減したら、旧プランと結果プランが
  名指す全インタフェースのルート／ingress qdisc を撤去してから
  結果プランの tc 行を再構築する（`tc class add` は既存クラスに
  対して "File exists" で成功扱いになりレートが変わらないため、
  行単位の適用では変更が効かない）。full apply でも構築前に
  同じ撤去を行う。実 tc の実行確認はこの環境では不可
  （cap_net_admin が無い）で、描画とファイルターゲットでの
  検証までが境界。実機確認は ED-02／Phase 6。

#### multilink: カーネル形態（実装済み、パッチ61 / ED-07）

2026-12-09 の本人決定（4つのデータプレーン選択肢がある以上、
Kernel でも multilink を持つ）を受け、パッチ60 で記録した
提案を次の形で実装した（agent crate の `kernelml`
モジュール）。VPP 形態がプラグイン内のパケット毎判断である
のに対し、カーネル形態は経路レベルの操舵であり、提案の
3つの判断点は 2026-12-09 に提案の方向で確定した。

形態:

- 変換: Kernel プレーンでは add-multilink-policy の行と
  トンネルのリンク行が vpp_api セクションにそのまま残る
  （操舵の入力として）。残りの VPP 行は従来どおり数えて
  注記に落とす。wan-rx attach のルールは経路レベルでは
  表現できないため数えて注記する縮退（判断3）。load-balancing
  を含むポリシーは、ECMP である旨の開示注記を出す（判断2）。
- 操舵単位: prefix 分類ルール1件につき、agent 専有の
  `ip rule`（優先度 20000＋ルール添字）と専有テーブル
  （200＋ルール添字）を1つずつ使う。帯域はルール53件分
  （優先度 20000〜20052、テーブル 200〜252）。割当の根拠:
  カーネルの既定 rule は優先度 0（local）／32766（main）／
  32767（default）で、テーブル 253／254／255 は default／
  main／local の予約番号。FRR と zebra-rs は本リポジトリの
  変換が生成する範囲では main テーブルへの経路投入だけで、
  fib rule の割当は行わない（FRR の PBR は未使用）。
  したがって 20000 番台の優先度と 200 番台のテーブルは
  ルーティングデーモンの割当と衝突しない（判断1）。容量を
  超えるルール集合は変換エラーにする（黙って落とさない）。
  テーブルの中身は選択中リンクへの経路（`via <対向
  アドレス> dev <デバイス>`。トンネルリンクはピア
  アドレス、WAN インタフェースはゲートウェイ。via の無い
  リンクは dev のみ）で、load-balancing の場合は nexthop の
  列挙（ECMP）。フォールバック drop は blackhole 経路、
  by-destination は rule 自体を置かない（通常の FIB に
  委ねる）。
- 選択: グループ順序 priority は「usable な最初のラベル」、
  link-quality は ml-core の Engine（VPP 形態と同一の適格性・
  ヒステリシス・best-effort フォールバック。agent は ml-core
  に依存するようになった）、load-balancing は「usable な
  全ラベルの ECMP 集合」。usable の定義はデバイスの
  operstate（up／unknown は可、down／不在は不可）で、品質は
  link-quality の選択にのみ効く（VPP 形態の priority と
  同じ）。ポリシーレベルの load-balancing によるグループ
  回転はパケットレベルの仕掛けであり経路レベルには無いため
  再現せず、グループは宣言順に試す（この意味の差は本節と
  変換の開示注記で明示し、隠さない）。default 経路
  （0.0.0.0/0）へのルールは ml-core と同一の
  override-default-route ゲートを通る。
- 適用の二経路: (1) sync の適用時、実ターゲットに合成した
  操舵対象がプランの multilink 行から選択を計算して
  reconcile する（品質は保存済みサンプルのうち 10 秒以内の
  ものだけを使う）。(2) デーモン常駐時は操舵ループ
  （ML-07 モニタの周期）が applied 状態を読み直し、モニタの
  品質供給で再評価して reconcile する。reconcile は冪等で、
  帯域内の自前の rule／テーブルにしか触らない（帯域外は
  他者の所有物として決して消さない）。
- 状態: 望ましい集合・品質サンプル・現在選択を
  `kernel-multilink.json` に永続化する（applied 状態と同じ
  stage＋fsync＋rename の規律）。再起動時は保存済み状態から
  reconcile で再構築する。
- フェイルセーフ: 品質サンプルは 10 秒より古ければ使わない
  （陳腐化した品質で操舵しない）。プローブ失敗は損失として
  数える（モニタの意味論どおりで、使えないリンクは適格性を
  失う）。applied 状態が読めない、または reconcile が
  3サイクル連続で失敗したら、帯域内の自前の rule／
  テーブルを全て外して通常経路へ戻す（陳腐な操舵を
  残さない）。
- Cradle にはこの形式を適用しない: cradle の転送は独自の
  eBPF パイプライン（XDP→TC→egress）で、経路は zebra-rs
  から gRPC tee で供給され、カーネルのポリシー経路を
  参照しない（phase5-dataplane-comparison.md）。cradle
  形式は §12.10（パッチ98 / ED-08）: 同じ選択機械で、
  zebra-rs 静的経路として文書へ注入する。
- 検証境界: 操舵判断と reconcile はフェイクの品質供給と
  フェイクのコマンドランナーで検証済み（適格性の切替、
  フォールバック、フェイルセーフ撤去、冪等な reconcile、
  帯域外の非干渉）。実経路の操作はこの環境では不可
  （cap_net_admin が無い）で、実機確認は ED-02／Phase 6 に
  残る。

### 12.4 Cradle プレーンの verb 配線（2026-12-09、パッチ62 / ED-08）

Cradle は §12 の導入以来、eBPF の有効化（system_config）だけが
cradle 固有で、残りの verb は Kernel プレーンと同じホスト描画を
共有してきた。本節で verb ごとの形を確定させる。原則は、cradle に
ネイティブな形がある verb はそちらに寄せ、無い verb は Kernel
プレーンのホスト／カーネルハイブリッド（§12.1）をそのまま使い、
ハイブリッドであることと cradle 側の欠けは数えるか明示する注記で
開示する（黙って落とす・推測で写像する、はしない）。根拠は
phase5-dataplane-comparison.md（読み取り要点1・2）と zebra-rs の
設定モデル（config.yang、playset の bgp-evpn-* フィクスチャ）。

| verb | Cradle での形 | 根拠・開示 |
|---|---|---|
| add-interface | ハイブリッド＋ネイティブ有効化: アドレスはホスト `ip`、ポートの eBPF 有効化は system_config | 従来どおり。LTE／WiFi はカーネル所有（AG-08） |
| add-lte | 方針注記（全プレーン共通） | モデム制御はカーネル委任（AG-08） |
| add-switch | **ネイティブ**: zebra 文書のブリッジドメイン（`bridge:` 一覧＋メンバーポートの `bridge:` リーフ。バインドは zebra-rs の段階的バインドで順序自由）。転送は eBPF エンジン | ブリッジデバイスとそのアドレスはホストコマンド: 同一コミットで作成されるデバイスへの `interface` アドレスは zebra-rs が落とす（YANG に明記された制限）ため文書に載せられず、ホストが先にデバイスを作り、zebra の bridge 作成（NLM_F_CREATE｜NLM_F_REPLACE）がそれを引き継ぐ。EVPN への拡張は描画しない: VNI や対向を運ぶ verb が flexiWAN には無い（写像元が存在しない） |
| add-tunnel（none） | ハイブリッド: カーネル VXLAN デバイス（fwvx）＋ cradle 注記 | cradle に経路トンネルの形は無く、デバイスは eBPF ポートではないためパイプラインは転送しない旨を注記で開示 |
| add-tunnel（psk） | ハイブリッド: GRE＋静的 xfrm SA ＋ cradle 注記 | cradle に ESP の形は無い（比較ドキュメント要点2）。ESP はカーネル xfrm が処理する |
| add-tunnel（ikev2） | ハイブリッド: GRE デバイス＋strongSwan（§12.5）＋ cradle 注記 | cradle に ESP の形は無く IKE はホストの charon が担う（psk 形と同じ理由、パッチ63 で ED-10 解決） |
| add-vxlan-config | ハイブリッド側の設定: 既定 VXLAN ポートはカーネルトンネルが使う | 従来どおり |
| add-route／add-ospf／add-ospf-interface／add-routing-bgp／add-routing-filter／add-routing-general | **ネイティブ（制御プレーン）**: zebra-rs の経路そのものが gRPC tee で cradle に届く | 形は制御プレーン側の既存描画（zebra YAML）。zebra-rs に無い葉は従来どおり理由付きで落とす |
| add-firewall-policy | ハイブリッド: ホスト nftables ＋ 開示注記（ルール数つき） | cradle の policy ステージは k8s 寄りで flexiWAN 等価は未検証（比較ドキュメント） |
| add-lan-nat-policy | ハイブリッド: ホスト nftables ＋ 開示注記（ルール数つき） | cradle の NAT はルータ用途では未成熟（比較ドキュメント要点2） |
| add-qos-policy／add-qos-traffic-map | ハイブリッド: tc HTB（§12.3） | トラフィックマップは §12.6 の識別導出が消費する。識別の無い集合では数えて注記（パッチ64 で更新） |
| add-multilink-policy | **ネイティブ（注入）**: §12.10（パッチ98） | sync エンジン所有の注入経路: 選択を zebra-rs 静的経路として文書へマージし単一の書き手で適用。wan-rx は数えて注記、load-balancing は ECMP 開示、gateway 無しリンクは操舵不可を開示。実転送は ED-02b.4 |
| add-dhcp-config | プレーン非依存: ホストサービスの設定 | 従来どおり |
| add-vrrp-group | 数えて未生成（全カーネル系プレーン共通） | cradle では仮想 MAC と XDP attach の干渉が未検証（比較ドキュメント） |
| add-application／remove-application | ハイブリッド: ホスト nftables 分類（§12.6） | cradle の eBPF 転送は netfilter forward フックを通らない可能性があり、その場合はホスト転送分にのみ効く（firewall と同じ留保）。パッチ64 で ED-11 解決 |

SRv6 の扱い（ED-09 の縮小）: zebra-rs のネイティブモデルは
SRv6 を含む（ロケータ、EVPN over SRv6 の encapsulation）が、
flexiWAN の verb 集合にはロケータ／SID／VNI を運ぶフィールドが
無いため、本パッチでも verb から SRv6 構成を描画する箇所は無い。
ただし Cradle プレーンについては「SRv6 を使わない」という
先送り自体はここで解除する: プレーンのネイティブモデルが
SRv6 中心であり、本節の L2 配線も同じモデルの上にあり、
cradle を選ぶことは SRv6 対応の制御プレーンを選ぶことと
同義だからである。ED-09 として残るのは (1) VPP プレーンの
linux-cp による seg6 encap 経路の変換範囲（未検証）と
cradle tee との排他、(2) verb レベルで SRv6 を要求する要件が
将来生じた場合の設計、の2点に縮小される。
パッチ100（2026-12-13）で (1) のコード半分を閉じた:
ピン留め VPP の linux-nl プラグインには seg6 処理が無く
（encap getter は MPLS のみ、ピン留めビルドで確認）、
seg6 encap 経路は linux-cp 変換を通らない上流境界である。
agent は VPP＋zebra-rs の apply 毎にカーネル FIB を検査し
変換できないプレフィックスを名指し警告する。排他は
Edge Ansible のプレーン切替収束（非選択プレーンの
サービス停止・無効化）で強制する。実機検証は
ED-09a/b として残る。

検証境界: 変換のフィクスチャ（ネイティブ／ハイブリッド／注記／
従来形の各経路）まで。cradle／eBPF の実走はこの環境では不可で、
実機確認は ED-02／Phase 6 に残る。zebra-rs のブリッジ引き継ぎと
段階的バインドの実挙動も同じ側である。

### 12.5 カーネル系 IKEv2：strongSwan 写像（2026-12-09、パッチ63 / ED-10）

§11.8 で候補として記録した「Kernel プレーン＋strongSwan」を
実装し、ED-10 を閉じた。対象は Kernel／Cradle 両プレーン
（Cradle は §12.4 のハイブリッド規律どおり、ESP はカーネル
xfrm が担い、IKE はホストの charon が担う）。合わせて
VPP プレーンの証明書配置（変換層の注記が約束してきた
「applier が配置する」の実体）も本パッチで実装した。

変換層（カーネル系）:

- トンネル形状は psk 形の GRE デバイス（`fwg<id>`）そのもの。
  ただし静的 xfrm state／policy は出さない（デーモンが交渉
  して入れる）。静的形（psk／none）の描画は従来どおり不変。
- ikev2 パラメータは swanctl 設定に描画し、プランの
  `host_files` 節に載せる。接続ファイルは
  `/etc/swanctl/conf.d/reflexion.conf`（0600、PSK を含む
  ため）1本に全接続と secrets を集約する。証明書モードの
  リモート証明書は `/etc/swanctl/x509/remote_certificate_<device-id>.pem`
  （0644、原典のファイル名規則）として別 host file にする。
- 写像（モデル → swanctl）:
  接続は `connections.tunnel-<id>`（`local_addrs`＝src、
  `remote_addrs`＝dst、`version = 2`）。ike proposal は
  `proposals = <enc>[-<integ>]-<dh>`、esp proposal は
  `esp_proposals = <enc>[-<integ>]`（DH は PFS のときだけ
  付ける）。`ike_lifetime` は接続の `rekey_time`、`lifetime`
  は child の `rekey_time`（いずれも 0 は backend の未設定
  センチネルとして省略し、strongSwan の既定に委ねる —
  0s をそのまま書くのは病理的なため）。`pfs` は独立した
  真偽値なので、true のとき ESP proposal に DH グループを
  含めて表す（esp の dh-group、無ければ ike の dh-group）。
  replay は child の `replay_window = 512` を常時描画する
  （原典の常時 replay-check と 448→512 の判断は §11.8／
  パッチ48 と同じ）。`role = initiator` は child の
  `start_action = start`（responder は既定の none）。
  TS は `local_ts`／`remote_ts` で、モデルに無い場合は
  GRE エンドポイント（`{src}/32[gre]`／`{dst}/32[gre]`、
  静的形の xfrm ポリシーが選ぶ対象の写し）にする。
  認証は PSK が local／remote とも `auth = psk`＋
  `secrets.ike-tunnel-<id>`（id は remote-device-id、
  無ければ dst）。証明書は local／remote とも
  `auth = pubkey`、remote の id は原典どおり
  `<remote-id>-<tunnel-id>` に修飾し、`remote.certs` に
  証明書ファイル名を書く。
- アルゴリズム写像: 暗号は aes-cbc→`aes<bits>`、
  aes-ctr→`aes<bits>ctr`、aes-gcm-16→`aes<bits>gcm16`
  （AEAD は integ 成分を持たない）、3des／des／null。
  鍵長は spec の `key-size` 欄か `-<bits>` サフィックス、
  既定 128。完全性は sha1-96→sha1、md5-96→md5、
  hmac-sha2-256-128→sha256、-384-192→sha384、
  -512-256→sha512、aes-xcbc-96→aesxcbc、cmac-96→aescmac。
  DH は modp／ecp の各群（modp-1024-160→modp1024s160 等）。
  strongSwan に名前の無いもの（rc5／idea／cast／blowfish、
  sha1-160／md5-128／des-mac／kpdk-md5、GMAC 系）は
  推測せず変換エラーにする。
- 数えて注記する縮退: (1) TS のポート範囲（カーネル
  バックエンドは単一ポートのみ受理する。プロトコルの
  無い単一ポートも付け先が無く同様）、(2) PFS を要求
  されたが DH グループがモデルに無い、または esp
  proposal 自体が無い場合（PFS なしで描画）、
  (3) responder 形（proposals がリクエストに無い）では
  strongSwan の既定 proposal が効く旨。
- DPD はモデルに存在しない（原典変換層にも backend の
  設定にも DPD パラメータは無い）ため、写像するものが
  無い。strongSwan の既定（`dpd_delay` 0＝無効）が
  適用される。
- ローカル証明書はトンネル設定では運ばれない（原典でも
  デバイス上で生成される）ため、local は証明書を名前
  指定せず、charon の資格情報ストア（ホスト側で配置
  済みのローカル鍵／証明書）から選ばせる。デバイス
  証明書の生成 verb（get-device-certificate）は本パッチ
  の範囲外で、従来どおり未実装。

実ターゲット（host_files 実行器。VPP プレーンの証明書
配置と共通）:

- EdgePlan に `host_files` 節（`{path, mode, content}`）
  を新設した（serde 既定値で旧 applied.json と互換）。
  sync エンジンの diff／描画にも含め、FileTarget は
  プラン保存だけなので自動的に乗る。
- RealTarget は結果プランへ収束する: 内容／mode が
  変わったファイルだけを stage＋fsync＋rename で書き
  （mode は stage 時に付ける）、記録（state ディレクトリ
  の `host-files.json`。path／mode と swanctl 接続名のみ）
  にあって結果プランに無いファイルは削除する。適用順は
  host_commands の直後・vpp_cli／vpp_api の前で、
  VPP プレーンの証明書配置はこの順序で満たされる
  （ikev2 profile の auth 呼び出しが名指すパスに、
  ファイルが先に在る）。
- swanctl の規律: 設定ファイルの内容が変わった場合のみ
  発火する。消えた接続は `swanctl --terminate --ike <name>`
  で終了させる（best-effort: SA が既に無い・charon が
  止まっている場合も許容し、失敗はジャーナルに明記
  する）。残る設定は `swanctl --load-all` で読み込む
  （失敗はエラーとして表面化させる）。swanctl CLI に
  接続定義の unload は無いため、最後の接続が消えた後も
  定義自体は charon の再起動まで残る（ファイルと SA は
  消える）。この strongSwan の性質は隠さずここに記録
  する。
- 失敗時のスナップショットは host_files の対象パス
  （記録∪プラン）の旧バイト＋旧 mode と記録自体を
  退避する。charon のロード状態はバイト復元では戻ら
  ないが、sync エンジンの前プラン再適用で実行器が
  再収束させる（host_config と同じ規律）。
- VPP プレーン: 変換層が証明書モードでリモート証明書を
  host file として
  `/var/lib/reflexion-agent/ikev2/remote_certificate_<remote-id>.pem`
  （0644）に載せ、ProdVppApiOps の既定 cert dir は
  変換層の定数（`IKEV2_CERT_DIR`）に一致させた。
  証明書モードで remote-device-id が無い場合はファイル名
  が付けられないため変換エラーとした（新規の明示エラー）。

Ansible: Edge Ansible に `edge_strongswan`（既定 false）を
追加し、strongswan-swanctl／strongswan-charon／
charon-systemd を導入、`/etc/swanctl/conf.d` と
`/etc/swanctl/x509` を用意して strongswan ユニットを
起動する（docker／ntop と同じ opt-in 方式。agent ユニット
への依存は足さず、ランタイム不在は agent 側が swanctl の
不在として明示エラーにする）。teardown は停止＋purge を
対向させた。パッケージ構成とユニット名は Ubuntu の
charon-systemd 前提で、26.04 での実走は未確認。

検証境界: 描画フィクスチャ（全パラメータ、PSK／証明書
認証、縮退注記、エラーパス）と実行器のテスト
（write/rotate/remove、パーミッション、load-all／
terminate の規律、証明書が profile 適用前に書かれる
ことの順序）まで。実 strongSwan での交渉や実 charon への
ロードはこの環境では不可で、実機確認は ED-02／Phase 6
に残る（交渉したとは主張しない）。

### 12.6 アプリケーション識別（2026-12-10、パッチ64 / ED-11）

原典の裏取り（flexiagent-src と fork backend）:

- agent 側の実体は `fw_traffic_identification.py` の
  識別 DB（traffic_id／category／serviceClass／importance の
  sqlite dict 群）と `fwtranslate_add_application.py`。
  アプリ毎に ACL を2本（宛先形 `fw_app_rule_<id>` と
  逆向き形 `..._reverse`）作り、serviceClass／importance を
  ACL の user 属性に載せ、fork 専用 API
  `classifier_acls_set_acls`（acl_list_id 0）で分類器に
  並べる。分類ポリサの attach も fork 専用
  （`classifier_acls_set_interface_policer`）で、§11.8 の
  とおり上流に同名義の受け口は無い。
- ルール形状は backend モデル（`appIdentifications.js`）の
  `{ip, ports, protocol}` で、検証は IPv4＋マスク／ポート
  範囲文字列／protocol は tcp・udp・空のみ。FQDN ルールは
  agent のリゾルバスレッドが解決し、解決済み IP を
  `update_traffic_identification_ips` で DB に差し戻す
  （＝動的 IP ルール更新パスは agent 内部の経路）。
- backend がデバイスに送るのは組織の全リスト
  （`{applications: [...]}`、appIdentification.js の
  `apply()`）。remove 側は実質送られない（opDevices は
  常に空）。更新は「新しい全リストの add-application」で、
  agent のルータ API が保存済み集合の模擬 remove を前に
  挿入する置換意味論である。ポリシー導入時は
  add-application が各ポリシー verb の前に前置される。

reflexion の設計（記録済みの立場の実装）: fork の属性
プラミング（ACL user 属性→分類器→QoS バッファメタデータ）
は複製しない。分類＋マーキングのループを reflexion 自前の
機械の中で閉じる:

1. 分類: アプリの IP ルール（宛先形＋送信元形の両形、
   原典の2本の ACL に対応）でトラフィックを同定する。
2. マーキング: マークする DSCP は (serviceClass,
   importance) から既存 QoS テーブル経由で導出する —
   traffic map でキューを引き、キューの dscp-rewrite を
   引く（egress map のスロット導出と同一。マップに無い
   組は bestEffortQueue、rewrite が無いキューは CS0）。
3. 消費: VPP では egress map／qos_mark（パッチ47で適用
   済み）が、カーネルでは DSCP キーの HTB 分類
   （パッチ60）が、付けられたマークをそのまま消費する。

変換層: `add-application` は最新の verb が集合全体を
置換し（上記の更新パスそのもの。sync エンジンの
incremental 経路でも singleton として upsert される）、
`remove-application` は集合を空にする。描画は `finish()`
に遅延する（導出が読む QoS 状態は verb 順に依らないため）。
FQDN ルールは数えて注記する（reflexion にリゾルバ
サブシステムは無く、`fqdn_resolver.*` は daemonconf が
起動失敗にする既存方針と一致）。未知の serviceClass／
importance は DSCP を導出できないため、そのアプリの
ルールを数えて注記する（backend スキーマが serviceClass
を自由文字列とする以上、エラーにはしない）。不正な
ip／ports／protocol は変換エラー（backend も同じ
フィールドを検証しており、契約外は推測しない）。

VPP プレーン（上流 classify プラグインのみ）:

- attach は `policer_classify_set_interface`、分類は
  IPv4 classify テーブル＋セッション。セッションの
  hit-next index がポリサ index を運ぶ（CLI 文法
  `classify session ... policer-hit-next <policer_name>` と
  `vnet_classify.h` の `unformat_policer_next_index`
  登録で裏取り。classify／policer のメッセージ CRC は
  ピン版数ツリー 26.06／27.02 で同一:
  classify_add_del_table 0x6849e39e、
  classify_add_del_session 0xf20879f0、
  policer_classify_set_interface 0xde7ad708、
  policer_add_del 0x2b31dd38）。
- classify テーブルは mask を1つしか持てないため、
  テーブルは mask 形状毎に作り、宛先形→送信元形の順に
  miss チェーンでつなぐ。ポート範囲は classify に範囲の
  符号化が無いため、16ビットポートフィールド上の
  dyadic ブロック（value/mask）へ厳密に分解する
  （1範囲＝最大で十数セッション、近似はしない）。
- ポリサは2系統。(a) マーカーポリサ: (class, importance)
  組毎に1つ、全アクション mark-and-transmit（導出 DSCP）。
  レートは結果に無関係（全アクションが同じマーク）なため
  10 Gbps 固定。(b) 閾値ポリサ: QoS ポリシーのある
  インタフェース×組毎に1つ、1R2C でレート＝RX×その
  重要度の閾値％、conform は mark-and-transmit、超過は
  low／medium が drop、high は落とさない（原典の規則
  そのまま）。ポリシーの無いインタフェースはマーカ
  系統のみ（マークが成果の全て）。
- 消費者の配線: QoS ポリシー record に
  classification_attached が立つインタフェースでは、
  共有分類ポリサ（パッチ47が「作成のみ・attach は計数」
  とした 2R3C）は作らない（閾値ポリサ群が置き換える）。
  パッチ47の attach 計数は、識別が描画された集合では
  「per-importance 形で適用」に変わり、描画されない
  集合では従来どおり数えて開示する。会計の差異は残る:
  原典は分類トラフィック全体を1つの 2R3C で色付けするが、
  reflexion は組毎の 1R2C で数える（集約の色判定は
  再現しない。注記で開示）。
- attach 先は LAN／WAN インタフェース。原典はトンネル
  インタフェースにも attach する（復号後の内側が
  見える）が、reflexion はトンネル数を数えて注記し、
  描画しない（外向きの内側はカプセル化前に LAN/WAN で
  分類される）。
- 収束（`VppApiOps::appid_converge`）: desired 状態は
  純粋計算（`appid_desired`）し、記録と異なれば全体を
  再構築する（テーブルのチェーン配線は作成時にしか
  決められないため、増分再配線はしない。識別の変更は
  設定イベントであり、状態は小さい）。agent 再起動時は
  同名ポリサを付け替えて index を学ぶ（名前→index の
  照会は client 切片に無い）。再構築の途中失敗で残った
  テーブルは attach されずセッションも無く、メモリのみ
  を占める（次回 apply の再構築が新しいチェーンに
  feature を向け直す）。

カーネル系プレーン（Kernel／Cradle）:

- 管理テーブル `ip reflexion` に専用チェーン
  `classify`（forward フック、priority -10＝フィルタ
  チェーンより前）を置く。ルール毎に宛先形／送信元形で
  `ip dscp set <導出値>` と `meta mark set
  <0x100|importance id>` を発行する（mark はこの
  トラバーサル内でのみ有効な分類フラグ＋重要度）。
  マーキングがフィルタの判定より前にあるため、egress の
  tc HTB（DSCP キー）がマークを消費できる。
- 色ラダー（分類ポリサのカーネル形）: QoS ポリシーの
  インタフェース毎に、分類済みトラフィック全体を数える
  共有 limit カウンタ2本（low／medium のレート＝RX×閾値％、
  バーストは原典のポリサ規則）が mark に色ビットを立て、
  重要度キーで drop する（low は low 超過で、medium は
  medium 超過で、high は落とさない）。カウンタが共有で
  ある点は原典の集約色付けと一致する（VPP 形との差）。
- パッチ60の計数2件の扱い: トラフィックマップは導出が
  消費するため、集合に識別があれば計数は消える（無い
  集合では理由を更新して計数のまま）。分類ポリサの
  閾値も、識別が描画された集合ではラダーとして適用され
  計数は消える（無い集合では「作用する分類済み
  トラフィックが無い」旨の理由で計数のまま）。
- ポート付きで TCP/UDP 以外のルールは nft でポート
  マッチできないため数えて注記する（ポート無しに
  広げて描くことはしない）。
- Cradle は同じホスト形（§12.4 のハイブリッド配線に
  追加）。cradle の eBPF 転送が netfilter forward フックを
  通らない可能性があり、その場合はホスト転送分にのみ
  効く（firewall のハイブリッドと同じ留保）。

閉じなかったもの: firewall／multilink ポリシーの
trafficId／trafficTags 参照ルールの展開。原典は識別 DB を
引いて ACL／ABF ルールへ展開するが、本節の機械は
分類＋マーキング＋QoS 消費のためにあり、参照展開は
しない（該当する変換注記の文言を実態に合わせて更新した）。
FQDN ルール（リゾルバが無い）と VPP のトンネル
インタフェース attach（上記）も開いたまま数えて開示する。

検証境界: 変換フィクスチャ（全プレーン: 分類ルール、
マーキング、更新パス＝置換と remove、消費者配線の注記、
縮退／エラーパス）、vppgen の符号化フィクスチャ
（classify 3メッセージ＋ポリサ config＋マッチ構築）、
applier の planner／パース／ディスパッチテストまで。
実トラフィックの分類はこの環境では不可（nft の構文
チェック `nft -c` も netlink がサンドボックスで遮断され
実行できない）で、実機確認は ED-02／Phase 6 に残る
（分類できたとは主張しない）。

### 12.7 リンクモニタ（2026-12-10、パッチ65 / ED-15）

原典の裏取り（flexiagent-src と aikonlee backend）:

- 管理側の定義は fork の追加機能で完成している: 組織
  レベルの再利用オブジェクト `linkMonitors`
  （`{name（org 内一意、≤50）, type: icmp|http,
  servers: [IP]（icmp 用）, urls: []（http 用）,
  timeout: ms（既定2000）, threshold: 許容成功率 %
  （0〜100、既定60）, attempts: 回数（既定3）}`）。
  CRUD は `/api/linkmonitors` で、golden master に
  収載され、reflexion の backend（汎用 CRUD）と
  api-client には実装済み。アタッチは WAN インタフェースの
  `monitorInternet` 設定が担う（fork backend の device
  record では Boolean（既定 true）だが、deviceLogic の
  jobParameters は WAN の add-interface params にそのまま
  コピーする。原典 agent はこの値をモニタの id として
  扱う）。
- デバイスへの配送: 原典 agent 側のワイヤは存在する。
  ジョブ `{entity: "agent", message: "add-link-monitor",
  params: {id, icmp: {servers, timeout, attempts,
  threshold}}}`（http は urls）、リクエストキーは
  `add-link-monitor-<id>`、保存先は system config DB
  （`FwSystemCfg.get_link_monitors`）。ただし translator
  （`fwtranslate_add_link_monitor.py`）は意図的な no-op
  （定義は WAN モニタスレッドへの設定入力であり、
  データプレーン行は生成しない）。
- ギャップ（名指しする）: aikonlee backend のどこにも
  このジョブを発行するコードは無い — LinkMonitor 文書＋
  インタフェース参照をジョブ化する deviceLogic ブリッジは
  fork に未構築で、管理機能は CRUD で止まっている
  （fork のフロントエンド `LinkMonitors.jsx` の注記が
  「management-side definition only — … has no effect on
  a real device」と明言している）。閾値の単位も境界で
  変わる: 管理側は %（60）、agent ジョブの例は回数
  （attempts 20 に対して threshold 12 ＝ 60%）。
  %→回数の変換は未構築ブリッジの責務という位置付けで
  記録する。
- デバイス側の消費（原典 `FwWanMonitor`、
  fwwan_monitor.py）: デフォルトルート毎（WAN
  インタフェース、またはトンネル経由の静的デフォルト
  ルート）に monitorInternet → モニタ id → icmp 設定を
  解決する。フォールバック既定値: servers
  [1.1.1.1, 8.8.8.8]（fwagent_conf.yaml の
  `monitor_wan.servers`）、probe_timeout 1000 ms
  （同 `monitor_wan.probe_timeout`）、window 20、
  threshold 12（fwglobals の WAN_MONITORING_WINDOW_SIZE／
  WAN_MONITORING_THRESHOLD）。プローブは `fping -I <dev>`
  で1秒 tick 毎に1サーバをラウンドロビン。サーバ毎に
  attempts 件のスライディングウィンドウ（成功で事前
  充填＝楽観的開始）。ヒステリシス: サーバは失敗 ≥
  threshold で down、成功 ≥ threshold で up。ルートの
  connected は「いずれかのサーバが up」。効果は3つ:
  (1) WAN フェイルオーバー（切断中はデフォルトルートの
  metric に WATERMARK 2,000,000,000 を加算）、
  (2) QBR 品質フィード（reflexion では ML-07 が別途
  担当）、(3) 報告。RTT は EWMA（除数16）。
- 報告チャネル（原典）: (1) `get-device-stats` 応答
  エントリの `wan_monitoring`:
  `{<dev_id>: {ifname, rtt, drop_rate, connected}}`
  — fork backend の Joi スキーマ（`periodic/
  deviceStatus.js`）に定義があり、それ以外の消費は
  fork backend 内に無い。(2) agent のインタフェース
  報告に載る boolean の `internetAccess` を backend が
  device record 上で 'yes'/'no' に正規化し、接続性変化
  イベント／通知と組織ヘルス集計に使う。

reflexion の設計: 上記のギャップを reflexion 側で補完
する（fork の半構築機能の completion であり複製では
ない）。backend 変更は不要（CRUD は既存、stats 変換は
未知フィールドを無視する）。

1. 変換層（edge.rs）: `add-link-monitor`／
   `modify-link-monitor`（add と同じ upsert）／
   `remove-link-monitor` を処理し、plan の新セクション
   `link_monitors: Vec<LinkMonitorDef>` と
   `monitored_links: Vec<MonitoredLink>` に載せる。
   原典同様データプレーン行は生成しない。検証: id 必須、
   icmp/http は排他的に1つだけ、targets は非空文字列の
   配列（空配列は許容し注記）、数値の既定値は原典 agent
   のフォールバック（timeout 1000／attempts 20／
   threshold 12）、attempts=0 または threshold=0 は
   Invalid。同一 id の再 add は置換。
2. アタッチ: add-interface（DPDK 形とカーネル所有形の
   両方）の WAN インタフェースと、dev_id を持つ静的
   デフォルトルート（add-route／add-route-zebra）から
   `monitorInternet` を捕捉する。意味論は原典どおり:
   absent／null のみが無効化、文字列はモニタ id、
   それ以外（Boolean true/false を含む）は既定値で有効
   （原典は boolean を id として引いて見つからず既定値に
   落ちる）。dev_id の無いデフォルトルートの
   monitorInternet は「原典ではトンネルキーで監視するが
   報告キーが無い」旨を注記する。remove-interface は
   同じ集合内のアタッチも落とす。finish() で、集合に
   無い id を指すアタッチは既定値フォールバックを
   注記で開示する。
3. sync 統合: entity_key は `link-monitor:<id>`。
   diff_plans は両セクションをレコード単位で diff する
   （host_files の diff を `diff_records` に一般化して
   共用）。plan_is_empty と render_plan（`# link
   monitors` セクション）にも追加。実ターゲットはこの
   セクションを物理適用しない（notes と同様、ランタイムが
   消費する）。モニタは設定であり、sync エンジンが唯一の
   適用者という原則に従う。
4. 実行時（新規 `linkmonitor.rs`）: ML-07 と同じ
   スレッド型（1秒 tick、applied state を毎回読み直す）。
   リンク毎に resolve（id→定義、無い／見つからない→
   既定値、http 定義→プローブしない・報告しない、
   targets が IP として解釈不能のみ→プローブしない）。
   ターゲット毎のウィンドウ（成功で事前充填）、
   threshold 回数のヒステリシス、any-server-up、RTT
   EWMA（除数16、初回シード）。設定変更でウィンドウ
   リセット（原典の set_monitoring_config 規律）。
   状態は `link-monitor-state.json` に stage+rename で
   公開する（形状は `{dev_id: {ifname, rtt,
   drop_rate, connected}}`、rtt/drop_rate は小数2桁に
   丸め）。資源ガード: attempts は MAX_WINDOW=1024 に、
   timeout は 60,000 ms に、threshold は attempts
   以下にクランプする（resolve 内）。
5. 報告（client.rs）: get-device-stats エントリに
   `wan_monitoring` を追加（状態ファイルが非空の
   ときのみ）。get-device-info のインタフェース
   エントリに、監視状態のある dev_id について
   `"internetAccess": <bool>` をマージする。
6. 起動（main.rs）: `real_target` のとき全プレーンで
   `spawn_link_monitor(state_dir)`（観測専用なので
   プレーン不問。file target／simulate では起動しない）。

意識的逸脱（モジュール doc にも記録）: (a) ルート
metric の書き換え（フェイルオーバー駆動）はしない —
第2の書き手になるため。状態は観測と報告のみ。
(b) ソースデバイス束縛なし（ML-07 と同じ既知の制限）。
(c) HTTP 定義はプローブしない（原典の WAN モニタも
icmp ブランチしか読まない）。(d) 失敗プローブは RTT
EWMA に触れない（ML-07 と統一）。(e) drop_rate は
最後にプローブしたターゲットのウィンドウ失敗率を
直接使う（原典の半減平均は表示平滑化として扱う）。

検証境界: 変換フィクスチャ（定義のパース／既定値／
形状エラー、置換／remove、アタッチの string/true/
absent/非 WAN、ルートアタッチの有無、未解決 id の
注記）、sync テスト（entity キー、増分 remove、
レコード単位の diff と描画）、スクリプト式フェイク
プローバによる実行時状態機械テスト（楽観的開始、
threshold での down／回復、any-target-up、既定値と
未知 id フォールバック、http 不探、撤回、設定変更
リセット、状態ファイル往復）、両報告チャネルの
クライアントテストまで。実 WAN での実プローブは
この環境では不可で、Phase 6／ED-02 に残る。fork
backend の実走による `wan_monitoring` 検証は Joi
スキーマのソース確認まで（稼働中の Node backend では
未実施）。

### 12.8 Edge Loopback（2026-12-10、パッチ66 / ED-16）

原典の裏取り（公式ドキュメント、flexiagent-src、
aikonlee backend）:

- 目的: 拠点ごとの安定したローカル IP。LAN サブネット
  から独立し、常時 up で、他エッジから到達可能。
  ユースケースは、LAN インタフェースが落ちていても
  デバイスへ直接アクセスできること（公式ドキュメント
  Management > Edge Loopback）。管理操作は Device
  settings → Interfaces タブ → Actions →「Add Edge
  Loopback」で一意な IP を入力し、Update device で
  反映する。OSPF 使用時はループバック IP が他エッジへ
  伝播される。
- 原典 agent のワイヤ: 通常の `add-interface` で、
  `dev_id` が `loopback:` で始まるもの
  （`fwutils.is_loopback_interface` は接頭辞判定）。
  `get_loopback_interface_id` は `loopback:<n>` を
  VPP ループバックインスタンス 16290+n に写像する
  （予約範囲 `LOOPBACK_ID_LOGICAL_INTERFACE =
  [16290, 16299]`、名前は `loop<16290+n>`、範囲外は
  None で変換が失敗する）。変換は
  `create_loopback_instance`（is_specified=1、
  user_instance=loopback_id）で作り、`params['addr']`
  を付け、netplan にも反映する。revert は
  `delete_loopback`。
- OSPF 広告は汎用の add-interface 規則そのもの:
  `routing` に 'OSPF' が含まれれば
  `ospf_network_add(dev_id, address=None,
  area=ospf.area（既定 0.0.0.0）)` が走り、ospfd.conf
  の `router ospf` ブロックに
  `network <インタフェースアドレス> area <area>` が
  追加される。
- fork backend の形状: デバイス文書の
  `edgeLoopbacks` 配列（`{name: 必須・最大50文字,
  ip: 必須・IPv4 バリデーション}`、モデルコメントは
  「Management-side only」）。参照先の
  `deviceLogic/edgeLoopback.js` はツリーに存在せず
  （ED-15 と同じ半構築パターン）、golden master にも
  loopback の記載は無い（fork の OpenAPI 未宣言
  フィールド）。fork の React frontend は DeviceInfo
  ページに一覧＋追加ダイアログ＋削除を持ち、
  `PUT /devices/{deviceId}` に `{edgeLoopbacks: next}`
  を送る。

reflexion の実装:

1. backend は変更なし: `update_device` が body の
   任意キーをデバイス文書へマージするため、汎用
   CRUD が `edgeLoopbacks` をそのまま運ぶことを確認
   した。api-client には型付きの実ギャップがあった
   ため `EdgeLoopback`（name/ip）と
   `DeviceRequest.edge_loopbacks`（wire 名
   `edgeLoopbacks`）を追加した。
2. 変換層（edge.rs）: `add-interface` の冒頭で
   `dev_id` が `loopback:` で始まれば
   `add_edge_loopback` へ dispatch する（原典と同じ
   dev_id 分類）。`<n>` は 0..=9 の整数でなければ
   変換エラー（インスタンス 16290+n、名前
   `loop<16290+n>`）。
   - VPP プレーン: `create loopback interface
     instance <16290+n>`、`set interface ip address
     loop<…> <addr>`、`set interface state … up`、
     `lcp create loop<…> host-if <alloc_host()>`。
     MAC は原典が設定しないので付けない（トンネル用
     ループバック機械 `add_loopback` の MAC/MTU/l2
     learn は内部機械向けであり、こちらでは原典の
     形に合わせる）。
   - Kernel/Cradle プレーン: host コマンドで
     `ip link add loop<…> type dummy`、
     `ip address add <addr> dev loop<…>`、
     `ip link set dev loop<…> up` を add 側で emit
     し、`addr_programmed=false` で登録する
     （finish の表駆動との二重化回避。カーネル所有
     デバイスと同じ規律）。
   - アドレス: 裸 IP（'/' なし）は /32（IPv6 は
     /128）を付ける。ドキュメントの手順と fork
     フィールドが裸 IP のため。不正なアドレス・
     プレフィックス長は変換エラー。
   - OSPF 広告: `routing` が文字列 "OSPF"（デバイス
     文書形）でも配列に "OSPF" を含む形（原典 agent
     の list 形）でも発火する。area は `ospf.area`
     （既定 0.0.0.0）。FRR は `network <addr_cidr>
     area <area>`、zebra-rs は host 名による
     per-interface の area エントリ（AG-05 の local
     announce と同じ形）。通常インタフェースの
     routing フィールドの扱いは変更していない
     （既存の乖離は本パッチの範囲外）。
3. remove は対称: `Iface.edge_loopback` 枝で、
   カーネル系は `ip link set … down` → `ip link del`、
   VPP は `lcp delete` → `delete loopback
   interface`。sync エンジンの entity キーは
   add-interface を `interface:<dev_id>` でキーイング
   するため、loopback エンティティは自動的に独立に
   収束する。
4. Frontend（Dioxus）: DeviceSections に「Edge
   loopbacks」節を追加した。fork の DeviceInfo に
   相当する画面には Interfaces タブ／アクション自体が
   無かったため、節として実装する: 読み取りは
   `GET /api/devices/{id}` の完全なデバイス文書から
   `edgeLoopbacks` を型付きで解釈し、一覧表示＋追加
   フォーム（name、IP）＋行ごとの削除を持ち、
   書き込みは `update_device` に
   `{edgeLoopbacks: next}` を送る（fork の React 版と
   同じワイヤ）。

検証境界: 変換フィクスチャ（プレーン毎の描画、
FRR／zebra-rs の OSPF 広告、remove の対称性、範囲外
dev_id・不正アドレスのエラー）、api-client の
往復テスト、frontend の wasm check まで。実 OSPF
広告のライブ確認（他エッジからの到達性を含む）は
Phase 6／ED-02 の領分で、この環境では実施できない。

### 12.9 ネットワークヒーリング（2026-12-10、パッチ67 / ED-17）

原典の裏取り（公式ドキュメント Management > AI Based
Network Healing、aikonlee backend、flexiagent-src）:

- 「AI Based Network Healing」は管理 backend 側の
  自動化であり、出荷コードのどこにも学習・ベース
  ライン推定は無い。「AI」はイベント検出＋レート
  リミッタ＋通知＋推奨文に対するマーケティング名。
- 中核機構は2つ。(1) STUN が報告する公衆 IP/ポート
  変動への抑制: `publicAddressLimiter`（1時間に5回
  の変動で当該インタフェースを1時間ブロック
  `publicAddrBlockTime`）。ブロックされると backend
  はそのインタフェースの全トンネルを **pending**
  （デバイス設定から外れ、再構築が止まる）にして、
  推奨文（「STUN を無効化せよ／Sync で再有効化」）付き
  通知を出す。2分毎の周期タスク
  `releasePendingTunnels` がブロック解除（waitForStun
  は3分経過）で pending を解放する。(2) 自己修復
  reconfig ループ: backend が get-device-info を
  ポーリングし、デバイス報告の reconfig ハッシュ
  変化（ドリフト）を検出すると reconfig ジョブで
  収束させる。エラーは `reconfigErrorsLimiter`
  （1分に5回で1時間ブロック）で数え、超過すると
  「Failed self-healing」通知になる。
- 有効範囲は常時オン（ヒーリング自体のポリシー
  リソースは fork に無い。通知設定のみ組織単位）。
  対象はインタフェース単位（リミッタのキー）、
  トンネル単位（pending）、デバイス単位（reconfig）。

そのままは複製できない（デルタを明示する）:
この機構は backend に住み、主信号は STUN が観測する
公衆アドレス変動だが、reflexion には STUN サブ
システムが無く（daemonconf は `stun` を起動時に
拒否する）、backend に pending トンネルの状態機械も
無い。一方ドリフト収束の半分は、sync エンジンが
常に望ましい設定へ収束させる設計そのものに内在
する。残る agent 側の半分を、この agent が実際に
持つ信号で設計したのが本節である。

reflexion の実装:

1. 信号: ML-07 品質モニタの公開スナップショット
   （`quality-state.json`、キー `tunnel-<id>`、新規。
   VPP フィーダとカーネル操舵ループの両方が発行
   する）と、リンクモニタの公開状態
   （`link-monitor-state.json`、ED-15）。トンネル
   ポリシーは、そのトンネルの品質が計測されている
   間だけ発火しうる（現状は `link-quality` multilink
   ポリシーが ML-07 ゲートを開いている間）。信号が
   無い・30秒より古い場合は `no-signal` と報告し、
   「健全」とは決して扱わない。
2. ポリシー: 何も有効化しなければ何も修復しない
   （opt-in）。運搬は reflexion 設計の
   `add-healing-policy` / `modify-healing-policy` /
   `remove-healing-policy`（原典にデバイス側ポリシー
   リソースは無いこと自体がデルタ）。プランの新節
   `healing_policies` に載り、sync が entity キー
   `healing-policy:<id>` で収束させる（データプレーン
   行は生成しない。リンクモニタ定義と同じ規律）。
   ポリシーは対象（tunnel＋`tunnel-id`、または
   link＋`dev_id`）、上限（`max-loss-pct` /
   `max-rtt-ms`、トンネルは少なくとも一方必須）、
   `sustain-cycles`（既定3）、`action`、
   `cooldown-secs`（既定900）、`max-attempts`
   （既定3）を持つ。
3. アクション: `restart-tunnel` はトンネルの
   request を除いた集合→全集合の順に
   `SyncEngine::resync` で再収束させて再確立する
   （適用者は sync エンジンのみ。resync は履歴を
   記録しないため、AG-10 のロールバック用スナップ
   ショットがトンネルの無い中間集合になることは
   決してない。除去フェーズが失敗したら全集合を
   戻してからエラーを返す）。`report` は記録のみで
   何も作動させない。リンクポリシーは `report` のみ
   （変換時に `restart-tunnel` を拒否する。監視
   リンクには安全な実行器が無く、リンクモニタは
   観測と報告が設計、ED-15）。
4. ガードレール: トリガーは `sustain-cycles` 回の
   連続違反評価で初めて成立する。作動後は
   `cooldown-secs` のクールダウン。`max-attempts`
   回で打ち止め（exhausted）となり、対象が健全と
   観測されるまで再開しない（回復時のスタンド
   ダウンで試行予算も戻る）。ポリシーが集合から
   消えれば実行時状態も忘れる。全トリガー・
   アクション・結果は `healing-state.json` の監査
   ログ（上限100件）に記録し、stats 応答の
   `healing` フィールドと `show --healing status`
   で公開する。
5. 設計から外したもの（理由つき）: 原典の STUN
   変動抑制と pending トンネル状態（STUN サブ
   システムが無く、設定する backend 側 pending
   状態も無い）。推奨文の生成（fork の推奨は通知内
   の人間向けテキストであり、ここでは監査記録が
   トリガーの事実を運ぶ）。ヒーリングからの経路
   metric／操舵の作動（操舵は multilink 自前の
   機械の領分であり、第2の書き手は禁止）。

検証境界: 決定ループはスクリプト式の信号フィードで
検証した（発火、クールダウン抑制、試行上限での
停止、回復スタンドダウン、古い品質の拒否）。
再確立の実行器はファイルターゲットで検証した
（トンネルの再収束と履歴不記録）。実トンネルでの
実修復は Phase 6／ED-02 の領分で、この環境では
実施できない。

### 12.10 Cradle multilink 操舵（2026-12-13、パッチ98 / ED-08）

ED-08 の残件（cradle の multilink 操舵）を、sync
エンジン所有の注入経路として実装した。cradle の転送は
カーネルポリシー経路を参照しないが、zebra-rs の RIB は
参照する（経路は gRPC tee で eBPF パイプラインへ届く）。
したがって操舵は、sync エンジンが既に所有する zebra-rs
設定文書への静的経路として表現する。

形態:

- 変換: cradle プレーンでも multilink リンク／ポリシー行を
  plan の API セクションに残す（kernel 形式と同じ操舵入力）。
  wan-rx は数えて注記する縮退、load-balancing は ECMP
  である旨を開示する（フロー単位ハッシュでパケット単位
  ではない）。gateway の無いインタフェースリンクは、
  zebra-rs の nexthop がアドレスでキー付けされ
  インタフェースのみの形が無いため操舵に使えず、変換時に
  開示する。
- 選択: kernel 形式と同一の望ましい集合・ml-core
  適格性エンジン・品質モニタ・陳腐化／フェイルセーフ
  規律を再利用する（`kernelml` の部品、`cradleml` が
  cradle 固有部）。
- 注入: 実ターゲットに合成した cradle 操舵コンポーネントが
  適用時に選択を計算し、plan の `routing_yaml` に
  `router/static/{ipv4,ipv6}/route` の操舵経路を
  マージした文書を返し、ターゲットがそれを適用する
  （文書は単一の書き手のまま）。常駐操舵ループは選択が
  変わった時だけ同じ導出文書を再適用し、計算中に sync が
  着地していたらその周期を飛ばす（古い導出で新しい plan を
  上書きしない）。fallback by-destination は操舵経路を
  置かない（通常の RIB が決める）、fallback drop は
  nexthop キー `blackhole` の破棄形式（上流
  `config-static.yang` で確認。ピン留め zebra-rs
  26.12.4 の受理は Phase 6 実機脚）。
- 単一 FIB の意味差: kernel 形式のルール毎テーブルと違い
  cradle は FIB が1つなので、重なるプレフィックスは
  最長一致が勝ち、同一プレフィックスの複数ルールは
  評価順の最初が勝つ。運用者の静的経路と同一
  プレフィックスの操舵は、黙って置換せず名指しで拒否する。
- 安全性: 管理インタフェースへ出る選択は除外＋拒否
  （F5）。マージ後文書も実ターゲットの nexthop 事前検査を
  通る。撤回は宣言的（ルールの無い plan は自身の文書に
  マージされ、操舵経路は不在で消える）。ループが
  3サイクル連続失敗したら操舵経路なしの文書を再適用する。
- 未検証として明記する点: トンネルリンクの操舵経路は
  出口デバイスがカーネルトンネルデバイス（eBPF ポート
  ではない）になる。cradle がそれをカーネルへ
  パントするのか落とすのかは実機でしか分からず、
  パリティとは主張しない。IPv6 操舵（ED-08b）も同じ
  注入経路で描画するが、受理と転送は実機脚。

検証境界: マージ・選択・拒否・撤回はフェイク
ランナーと engine 統合テストで検証済み。実 cradle
転送・品質再選択・キャリア断切替は ED-02b.4／Phase 6。

### 12.11 WAN デフォルト経路候補（F60、2026-12-25）

第24弾で AF-XDP IPv6 steering が F60 で FAILした：
gateway6 派生の FRR 静的 `::/0`（distance 1）が
ホスト RA のカーネル既定経路（distance 0）に負けて
linux-cp 経由で VPP FIB に載らず、FIB 読み戻しが
必須扱いして全 apply が 502 になった。IPv4 gateway
は `0.0.0.0/0` を導出しておらず、本人はこれを設計
ではなく原典互換の不足と判定した（2026-12-25：
IPv4 は原典と同じ動作、IPv6 拡張も同じポリシー、
実装方法が netplan かどうかは問わない）。

形態は候補モデルである。静的 gateway／gateway6、
DHCP 学習 IPv4、RA／DHCPv6 学習 IPv6（gateway6 の
ある WAN では RA 候補を作らない）、NetworkManager
学習、運用者デフォルト経路（トンネルデフォルト
含み、外側 endpoint の被覆経路が無ければ名指しで
失敗する再帰事前検査付き）が、共通インタフェース
metric で競合する（運用者 metric 無しは0、agent
境界で WAN metric 無しは100で注記、保存時・apply
時に `0 <= metric < 2,000,000,000` を検証）。同
metric は ECMP、carrier down は除外、link-monitor
down は原典の 2,000,000,000 ウォーターマークを
加算し、全滅でも候補は残る。multilink ポリシーは
従来どおり素の DIA より優先する。原典動作を再現
するのは転送 FIB のみで、ホスト管理デフォルト
経路は奪わない。

描画はプレーン毎である。VPP は agent 自身の FIB
source（優先度15、linux-cp の静的16・動的17に
勝つことをピン留め VPP 27.02 で実測）へ route-v2
バイナリAPIで集合置換し、preference は実効 metric
の密順位、読み戻しは候補集合の存在を確認する
（別候補の勝利・nexthop 未解決は apply 失敗に
しない）。kernel は転送用 table 199 と入口 rule
（multilink steering 帯より後）で、main table の
非デフォルト経路を管理経路と main デフォルトを
除いて鏡像する。cradle は zebra-rs 静的経路の
勝利グループのみを nexthop 別 metric で描画する
（同一 link-local nexthop はアドレスキーで畳まれ
注記。interface leaf はピン留め zebra-rs が拒否
することを実測し、既存描画からも除去した）。

単一適用者は不変である。link monitor・carrier・
学習 gateway の観測者は runtime overlay
（`default-route-runtime.json`）のみを書き、変化時
に sync engine へ再収束を要求する。§12.7 の意識的
逸脱 (a)「metric 書き換えはしない」はこの形で
置き換えられた。probe は WAN ホスト netdev へ
束縛し（原典 `fping -I` 相当）、束縛できない
判定は作動させず注記する。対象家族の target が
無い家族は降格しない（既定 target は IPv4／IPv6
両家族）。

制限として明記する：候補デフォルトは OSPF／BGP
へ再配布されない（ミラー方式はプローブで成立
しなかった）。DHCP／RA 取得はホスト所有のままで、
agent は割り当て済み WAN のホスト main table の
`dhcp`／`ra` 既定経路から学習して再描画する。
FRR 非デフォルト静的経路の metric は同一 prefix
内の distance 順位として描画する（FRR に metric
字段は無い）。switch member WAN の gateway は
候補を作らず注記する。PPPoE はサブシステムが無く
候補を導出しない（将来の peer gateway は学習候補
として入る接続点のみ）。既存 gateway＋metric
設定は次回 apply から転送デフォルトを持ち、運用者
`::/0` は導出候補を抑制しなくなる。実機再検証は
第25弾待ちで、合格は記録せず、ED-02b.2／ML-01a
と ED-02b.1 は開いたまま未決親21件不変である。

第25弾（2026-12-25、単一VM netns版）は判定どおり、
格上げなしで実施した。AF-XDP 静的候補中核は PASS
（metric 順序／swap、同 metric ECMP、link-local
gateway6、ホスト main 既定経路不変、F60 の502
解消）。carrier／monitor／再起動／撤回は PARTIAL
（F61：overlay 変化が sync の空 diff Noop に吸収
され再収束が走らず、VPP 系 carrier の読み先も
linux-cp tap だった。パッチ191で runtime 再収束
経路を新設——適用済みプランをターゲットロック下で
候補のみ再収束させ、失敗・プレーン跨ぎは通常の
full sync へ格上げ——し、carrier は物理 netdev
解決に修正）。kernel は PARTIAL（F62：転送用
table 199 未存在時の読みが失敗し初回 apply が502、
補足では事前作成後に交通成立。パッチ192で未存在
読みを空扱いとし、multilink 帯域テーブルと分類器
を一元化。第26弾では flush で消えない table を
再起動か明示消去で未存在に戻して初回 apply を
確認する）。cradle は FAIL（F63：ピン留め
zebra-rs 26.12.1 が apt インデックスから消え、
26.12.4 では読み戻しで全 apply 502。機構訂正：
版差ではなく読み戻しコマンド形式の誤りで、
`vtyctl vtysh -c show running-config` は両版とも
CLI brace 形式、native の `show running-config
yaml` が期待する YAML を返すことを両版実物
プローブで確認。パッチ193で native YAML 読み戻し
へ切替え、`error reply:` を名指しで拒否し（vtyctl
は拒否文書でも終了コード0）、bgp redistribute は
拒否される `kernel` の代わりに `connected` を
描画し（kernel 経路は再配布されない制限）、ピン
26.12.4＋直接 deb フォールバック＋hold とした）。
運用者／Tunnel／学習は PARTIAL（F64 候補：学習
overlay 空はラボ注入失敗——RA 衝突と DHCP onlink
不足——と F61 に隠れた未検証であり、製品修正は
ない。第26弾の再現形状とキャプチャ一覧は
ランブックに固定した。Tunnel 非再帰は未実施）。
プレーン切替は PARTIAL。ED-02b.1／b.2・ML-01a は
閉じず、閉じた親はなく未決親21件不変である。
F61〜F64 の実機再検証は第26弾待ちである。
