# Phase 5 設計 — reflexion Edge（VPP+DPDK ベース）

作成: 2026-12-01。§5.31 の決定（初期ベースは現行 flexiEdge と同じ VPP+DPDK＋FRR）と §5.32 の調査結果（伝達は VPPSB tap-inject の後継である linux-cp）を受けた設計。実装は Phase 4 の agent crate（reflexion-agent）を土台にスライス単位で進める。

## 1. 目標と範囲

- 目標: Phase 4 の Rust agent が受け取る sync-device の設定一式を、実機の VPP／FRR／Linux に適用できるようにする。現行 flexiEdge（Python agent＋改造 VPP＋FRR）と管理面の互換を保ちつつ、agent を Rust 単一バイナリに置き換える。
- 対象外（今回の Phase 5 スコープ外）:
  - SRv6（2026-12-01 本人決定で先送り。zebra-rs の seg6／nexthop オブジェクト経路と linux-cp の変換範囲の検証は将来課題）
  - アプリケーション識別（データプレーンの外、agent 側の分類＋マーキングとして別途設計）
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
| FRR | Ubuntu 26.04 公式（`apt install frr`） | resolute 向けの保守が Launchpad で継続していることを確認済み |
| DPDK | Ubuntu 26.04 公式に 25.11 あり（universe） | ただし VPP の FD.io パッケージは DPDK を自前に同梱する（vpp-plugin-dpdk）ため、VPP が使うのはそちら。ディストリ版 DPDK は他の DPDK アプリ用 |
| VPP | Ubuntu 公式には無いため **FD.io 公式 apt リポジトリ（packagecloud fdio）** から | `apt install vpp vpp-plugin-core vpp-plugin-dpdk`。release リポジトリか安定ブランチ（例: fdio/2606）を環境構築時に固定する。resolute 向けビルドの有無は環境構築時に最終確認する |

## 9. DPDK／VPP のテストの考え方

- 変換層（本 Phase の実装）は golden テストで検証する。実パケットは流さない。
- VPP の機能確認は DPDK ハードウェアなしでも可能: startup.conf で `dpdk { no-pci }` とし、tap／af_packet インタフェースで設定投入と疎通のスモークテストを行う（コンテナ／VM で実施可能）。これは Phase 6 の実機結合の前段として位置づける。
- DPDK PMD そのものの検証（vfio-pci バインド、実 NIC での転送性能）は、対応 NIC のある実環境（本人の Ubuntu 26.04 環境）でのみ可能で、Phase 6 で行う。DPDK 自体の単体テストは上流の責務であり、本プロジェクトでは実行しない。

## 10. 未決事項

- FD.io リポジトリの resolute（26.04）向けビルドの有無と、固定する VPP 安定ブランチ（環境構築時に確認）。
- FRR の設定投入方法（frr.conf 差し替え＋reload.py か、vtysh への逐次投入か）。生成物の差分管理がしやすい前者を第一候補とする。
- zebra-rs への制御プレーン差し替え時期（初期は FRR。linux-cp の伝達は両対応のため、差し替えは FRR 設定生成を zebra-rs の CLI／YAML 生成に替える作業として切り分け可能）。
- 実機検証環境（本人の WSL／実機／VM のどれを使うか）。
