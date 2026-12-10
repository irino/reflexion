# Phase 5 データプレーン比較 — flexiWAN 仕様の機能が各データプレーンで実装できるか

作成: 2026-12-01。前提は Ubuntu 26.04 ベースの新 Edge。比較対象は次の4つ。

- **kernel**: vanilla Linux カーネル転送。制御は zebra-rs（netlink でカーネル FIB へ）、周辺機能は nftables／tc／strongSwan／keepalived／dnsmasq 等の標準部品。
- **cradle**: zebra-rs＋cradle-rs（XDP/TC の eBPF 転送、経路は gRPC で tee）。
- **VPP+XDP**: VPP を AF_XDP で NIC に接続（DPDK なし）。制御は現行製品同様 FRR 系を想定（zebra-rs は VPP を駆動しない）。
- **VPP+DPDK**: 現行 flexiEdge の構成そのもの。flexiWAN 仕様の機能は定義上すべて実装済み（出荷実績が基準）。

凡例: ◯ = 実績または標準機能で実装できる、△ = 部分的／自前実装や併用が必要／未検証、✗ = そのデータプレーンでは実装できない（他で代替するしかない）。

## 機能リストの根拠

flexiEdge が Backend から受け取る設定 verb（aikonlee fork の deviceLogic 実測）: add-interface／add-lte／add-switch、add-tunnel（IPsec: IKEv2 または静的鍵、GRE 併用。peer トンネルあり）、add-vxlan-config、add-route、add-ospf／add-ospf-interface、add-routing-bgp／add-bgp-network／add-routing-filter、add-firewall-policy、add-lan-nat-policy、add-qos-policy／add-qos-traffic-map、add-multilink-policy（パス選択＋リンク監視連動）、add-dhcp-config、add-vrrp-group、アプリ識別（appIdentification）とアプリルール、デバイス統計／トンネル統計／ログ／トレース。

## 比較表

| 機能 | kernel | cradle | VPP+XDP | VPP+DPDK |
|---|---|---|---|---|
| L3 転送・静的/OSPF/BGP・VRF | ◯ zebra-rs 本体 | ◯ zebra-rs FIB tee | ◯ FRR＋VPP | ◯ 現行実績 |
| IPsec トンネル (IKEv2/静的鍵, GRE) | ◯ XFRM＋strongSwan | ✗ cradle に ESP 暗号化なし（カーネル XFRM 併用のハイブリッドなら △） | ◯ VPP ネイティブ (IKEv2 plugin) | ◯ 現行実績 |
| VXLAN オーバーレイ | ◯ カーネル標準 | ◯ EVPN が本業（L2 拡張の素の VXLAN は要確認） | ◯ | ◯ |
| SRv6 / SR-MPLS | △ カーネル seg6 の範囲（不足する振る舞いあり） | ◯ 最も強い（RFC 8986 フルセット） | ◯ VPP 実装あり | ◯ VPP 実装あり |
| NAT (SNAT masquerade / DNAT・ポートフォワード) | ◯ nftables | △ L4 サービス NAT と conntrack はあるが、ルータ的な egress SNAT は計画段階という記録 | ◯ NAT44 | ◯ 現行実績 |
| ファイアウォール (ステートフル) | ◯ nftables | △ policy ステージはあるが k8s ポリシー寄り。flexiWAN の FW ポリシー等価は未検証 | ◯ ACL/ABF | ◯ 現行実績 |
| アプリケーション識別＋アプリルーティング | △ カーネルに L7 識別なし。nDPI を nfqueue 連携する自前実装が要る | ✗ DPI 相当なし（L7 ステージの言及のみ） | △ VPP 本体に DPI なし（現行製品の分類実装に依存） | ◯ 現行製品がうたう範囲 |
| QoS (帯域制御・クラス分け) | ◯ tc (HTB/CAKE) が最も柔軟 | △ シェーピングの公式実装なし。tc qdisc との併用可否が論点 | ◯ VPP QoS | ◯ 現行実績 |
| マルチリンク / SLA ステアリング | △ 部品は揃う（policy routing＋fwmark＋リンク監視）。統合は agent 側の実装 | △ SR Policy 的誘導は可能だが flexiWAN 等価は自前 | ◯ 現行製品の実現範囲 | ◯ 現行実績 |
| DHCP サーバ (LAN) | ◯ dnsmasq/Kea（データプレーン外） | ◯ 同左（カーネル側サービス併用） | ◯ 現行製品構成 | ◯ 現行実績 |
| VRRP | ◯ keepalived | △ 仮想 MAC と XDP attach の干渉など未検証 | ◯ VPP vrrp plugin | ◯ 現行実績 |
| L2 スイッチ / ブリッジ / VLAN | ◯ kernel bridge | ◯ EVPN ブリッジ/FDB が本業 | ◯ | ◯ |
| LTE / WiFi インタフェース | ◯ カーネルドライバ＋hostapd をそのまま使用 | ◯ cradle を付けないポートは通常動作 | △ VPP に渡さないポートはカーネルに残せる（AF_XDP の利点） | △ DPDK が掴んだポートはカーネルから見えない |
| BFD | ◯ zebra-rs | ◯ zebra-rs | ◯ FRR/VPP | ◯ |
| 統計・可視性 | ◯ カーネル統計＋sFlow/IPFIX 系 | ◯ eBPF カウンタ、FDB 逆チャネル | ◯ | ◯ |

## 性能と運用の目安

| 観点 | kernel | cradle | VPP+XDP | VPP+DPDK |
|---|---|---|---|---|
| plain L3 転送性能 | 基準 (1.0) | cradle の通常パイプライン（XDP→TC→egress の多段フック）で物理 NIC 約 0.63（cradle-rs 公式測定、xdp-tc-fast-path.md）。単一フック計測（veth）では tc-only +10%／xdp-only +17% とカーネルを上回る（ebpf-mode-benchmark.md） | ドライバ依存で中〜高。ゼロコピーは XDP ZC 対応ドライバのみ。コピーモードでは大幅低下 | 最速級（ただし NIC・コアを占有） |
| NIC 互換性 | 最良（全カーネルドライバ） | XDP 対応ドライバ（generic XDP は低速） | XDP 対応ドライバ＋キューの事前設定。公式ドキュメントで "Under development"、MTU は 3000 以下が目安 | DPDK 対応 NIC のみ。ポートはカーネルから消える |
| VM / 仮想環境 | ◯ | ◯ veth/virtio でも動作 | △ virtio の AF_XDP は制約あり | △ virtio-net-pci 等に限定 |
| 保守性 | 標準部品のみで最も軽い | Rust 一貫。ただし若いプロジェクト（cradle 1.x） | VPP 本体の保守負担は DPDK なしでも残る | 最も重い（reflexion で置き換えたい動機そのもの） |

## 読み取り（要点）

1. **共通部分は大きい**。ルーティング、VXLAN、NAT、FW、QoS、VRRP、DHCP は kernel と VPP 系で揃い、「選択式」にしても設定モデルの大半は共通化できる。
2. **cradle の欠けは2つ**。IPsec（flexiWAN トンネルの本体）が無く、NAT もルータ用途では未成熟。cradle を選ぶ場合は「トンネルは SRv6/VXLAN に寄せる」か「IPsec はカーネル XFRM とのハイブリッド」という設計判断が前提になる。
3. **アプリ識別はどのデータプレーンの標準機能でもない**。現行製品も自前分類であり、選択式にするならアプリ識別はデータプレーンの外（agent 側の分類＋マーキング）に置くのが筋。（2026-12-10 追記: この方針どおり phase5-design §12.6 で agent 側の分類＋マーキングとして実装した（ED-11／パッチ64）。分類の実体はプレーン毎に上流 classify プラグイン（VPP）と nftables（カーネル系）に置く。）
4. **VPP+XDP は「VPP の機能そのまま、NIC 占有なし」**が売りだが、AF_XDP プラグイン自体が開発中扱いで、性能はドライバのゼロコピー対応に強く依存する。DPDK の置き換えとしては「互換維持用」の位置づけが現実的。
5. 選択式の実装コストは、データプレーンごとに「設定生成（agent の apply 先）＋検証」が要ること。既定を kernel に置けば、どの環境でもまず動く基準が確保できる。

根拠: fork の deviceLogic verb 一覧（ローカル実測）、cradle-rs 公式 design ドキュメント（ebpf-mode-benchmark.md、kube-proxy 計画ドキュメント）、srv6.md の zebra-rs 実装紹介、FD.io VPP AF_XDP ドキュメント（2026-12-01 確認）。
