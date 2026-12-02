# Phase 5 データプレーン性能リファレンス（zebra-rs のデータプレーン4種）

作成: 2026-12-03。制御プレーンに zebra-rs を選んだ場合のデータプレーンは
次の4種とする（2026-12-03 本人決定）。

1. **Kernel** — zebra-rs が netlink でカーネル FIB に入れ、カーネルが転送
2. **Cradle-rs** — zebra-rs が管理下で cradle エンジンを起動し、経路を
   eBPF FIB にも tee する（XDP＋TC 転送）
3. **VPP+AF-XDP** — zebra-rs → カーネル FIB → linux-cp → VPP FIB。
   VPP の NIC 接続は AF_XDP（NIC はカーネル管理のまま）
4. **VPP+DPDK** — 同上で VPP の NIC 接続が DPDK PMD（NIC を占有）

## 結論の要約

- 実 NIC では **VPP+DPDK が最速**（コアあたり素の IPv4 転送で約9〜12 Mpps、
  コア数にほぼ線形にスケール）。次点が VPP+AF-XDP で、ゼロコピーが効く
  ドライバでは DPDK の7〜8割程度の実測がある一方、コピーモードや
  ドライバ相性で1桁落ちる例もある。
- Cradle-rs の通常構成（XDP→TC→egress の多段フック）は物理 NIC で
  **カーネルの約0.63倍**（公式測定）。単一フック化した計測（veth）では
  カーネルを上回る（tc-only +10%、xdp-only +17%）が、単一フックモードは
  ベンチマーク専用で本番不可、L3 以外（NAT・ポリシー・L2）は無効になる。
- 仮想 NIC（virtio-net）では天井がホスト側（vhost）に移り、方式差は縮む。
  素の vhost-net ではキューあたり小パケット 1〜2 Mpps 程度が上限で、
  マルチキュー化のほうが効く。SR-IOV パススルーなら実 NIC と同じ結論。

## 実 NIC での実測値

いずれも 64B 級・素の転送系の公開値。条件が揃った直接比較は存在しない
ため、絶対値の横並びではなく桁と傾向を見ること。

| データプレーン | 実測 | 条件・出典 |
|---|---|---|
| Kernel | 約 2 Mpps/コア（500 ns/パケット） | xdp_fwd 計測時の netstack 値 [4] |
| Cradle-rs（通常構成） | カーネルの約 0.63 倍 | 物理 NIC、公式設計文書 [1] |
| Cradle-rs（xdp-only、参考） | 1.63 Mpps（カーネル比 +17%） | veth＋namespace、生成と転送が同一コアを共有。ベンチマーク専用モード [1] |
| Cradle-rs（tc-only、参考） | 1.53 Mpps（同 +10%） | 同上 [1] |
| XDP 単体（xdp_fwd、参考） | 約 4.7 Mpps/コア（213 ns/パケット） | カーネルの約2倍 [4] |
| VPP+AF-XDP | NDR 7.56 Mpps（1コア/2スレッド、L2 パッチ） | Ice Lake＋XXV710、カーネル同梱 i40e、ゼロコピー [7] |
| VPP+AF-XDP（悪条件） | 0.51 Mpps/コア | 同上検証で i40e を最新 OOT ドライバに替えた場合 [7] |
| VPP+AF-XDP（悪条件） | 約 0.4 Mpps（DPDK は 4.5 Mpps 超） | ARM LX2160、ゼロコピー有効化できずコピーモード [8] |
| VPP+DPDK | PDR 約 8.98 Mpps（1コア）、19.1（2コア）、23.8（4コア、2×10G 上限） | CSIT、Xeon＋X520（2016年頃） [5] |
| VPP+DPDK | 約 12 Mpps/コア | CSIT、Haswell 機の報告 [5] |

補足:
- CSIT の担当者は AF_XDP の結果を「quite unreliable」と評しており、
  リリース間で大きく上下する [6]。
- zebra-rs と cradle の関係: zebra-rs 単体では eBPF は動かず、実転送は
  cradle エンジン（別バイナリ `/usr/bin/cradle`、cradle-rs の .deb で配布）
  が担う。`system ebpf enabled true` で zebra-rs が子プロセスとして
  起動・監督し、経路はカーネル FIB と eBPF FIB の両方に入る [2][3]。

## 仮想 NIC（virtio-net）での実測値と注意

| 観点 | 内容 | 出典 |
|---|---|---|
| vhost-net の天井 | キューあたり小パケット 1〜2 Mpps 程度。単一 VM で +1 Mpps は可能だが、キューを増やして複数 vCPU に分散させるのが定石 | [10] |
| ゲスト内 DPDK vs AF_XDP | testpmd で virtio PMD 8.86 Mpps、AF_XDP PMD 6.33 Mpps（差は約1.4倍）。ただしホストは vhost-user（polling）の好条件で、AF_XDP 側は NAPI の CPU 消費が大きい | [9] |
| DPDK の PVP ゼロロス | 64B で 6.93 Mpps（物理→VM→物理、DPDK 18.05 レポート） | [11] |
| virtio の AF_XDP ゼロコピー | 一般には未対応（対応表で virtio_net は Zero-copy: No）。2024年のパッチ系列で xsk ゼロコピー送信が提案され、新しめのカーネル（6.11以降の言及あり）でのみ交渉できる場合がある。VM では VPP+AF-XDP はコピーモードになりがち | [9] |
| SR-IOV パススルー | 実質実 NIC として扱えるため、実 NIC の結論（VPP+DPDK 最速）がそのまま適用できる | — |

## reflexion への含意

- 既定は VPP+DPDK（現行互換の基準）。VM 対象の Edge では DPDK が
  効かない構成（no-pci）も併せて用意済み。
- zebra-rs 選択時はデータプレーンも選択式にする（Kernel / Cradle-rs /
  VPP+AF-XDP / VPP+DPDK）。Cradle-rs は zebra-rs 専用（FRR では選べない）。
- VPP+AF-XDP と VPP+DPDK で agent が生成するプランは同一で、差は
  ホスト側の VPP 接続方法（startup.conf とインタフェース作成）にある。

## References

1. cradle-rs 公式設計文書 `ebpf-mode-benchmark.md`（多段構成で約63%の
   引用元 `xdp-tc-fast-path.md` を含む）
   https://github.com/cradle-rs/cradle-rs/blob/HEAD/docs/design/ebpf-mode-benchmark.md
2. srv6.md: zebra-rs: Rust Routing Stack with an eBPF SRv6 Data Plane
   https://srv6.md/implementations/zebra-rs/
3. zebra-rs 公式ドキュメント 第16章 eBPF Data Plane
   https://zebra.rs/docs.html#ch-16-00-ebpf
4. LWN: xdp: Add packet queueing and scheduling capabilities
   （xdp_fwd 4.7 Mpps vs netstack 2 Mpps）
   https://lwn.net/Articles/901046/
5. FD.io CSIT メーリングリスト（IPv4 転送 PDR の実測表ほか）
   https://lists.fd.io/g/csit-dev/messages?page=202&before=1469791735000000000000&subsort=1
6. csit-dev: af_xdp performance is wrong in CSIT report ?
   https://lists.fd.io/g/csit-dev/topic/95465124?msg=4572
7. csit-dev 同スレッド内の Intel ラボ検証（XXV710、NDR/PDR 表）
   https://lists.fd.io/g/csit-dev/messages?page=9&after=1673452399793238319&subsort=1
8. SolidRun フォーラム: XDP performance - NXP LX2160
   https://community.solid-run.com/t/xdp-performance/567
9. LWN: virtio-net: support AF_XDP zero copy
   （ゲスト内 testpmd の virtio PMD / AF_XDP PMD 比較を含む）
   https://lwn.net/Articles/977960/
10. Proxmox フォーラム: Network packet loss in high traffic VMs
    （vhost-net のキューあたり 1〜2 Mpps の実務感覚）
    https://forum.proxmox.com/threads/network-packet-loss-in-high-traffic-vms.114993/page-2
11. Intel: Vhost/Virtio Zero-Packet-Loss Configuration Optimization
    （DPDK 18.05 の PVP ゼロロス実測）
    https://www.intel.com/content/www/us/en/developer/articles/technical/vhostvirtio-zero-packet-loss-configuration-optimization.html
