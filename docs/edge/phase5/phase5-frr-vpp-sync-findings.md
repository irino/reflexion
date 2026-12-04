# Phase 5 調査メモ — 従来 flexiEdge の FRR→VPP 伝達と、zebra-rs の netlink 挙動

作成: 2026-12-01。一次資料は flexiEdge agent の実ソース（gitlab.com/flexiwangroup/flexiagent、dev ブランチ先端 0da70af を `reference/flexiagent-src/` に clone して精査）と、zebra-rs のローカル clone（LSVR スパイク時のもの）の fib 実装。

## 従来の伝達方式: VPPSB の tap-inject（agent 自身は経路同期をしていない）

結論: 経路の同期役は agent ではなく、改造版 VPP に組み込まれた **VPPSB（VPP Sandbox）の netlink／router プラグイン（tap-inject）**だった。

流れ:

1. agent が VPP を起動し、インタフェースやトンネルを VPP API／vppctl で作ったあと、start-router の手順で `vppctl enable tap-inject` を実行する（fwtranslate_start_router.py の手順コメント step 05、実コマンド `vpp_enable_tap_inject`）。
2. tap-inject が有効になると、VPPSB が VPP の各インタフェースに対応する Linux 側 tap デバイス `vppX` を作る（fwnetplan.py のコメント: "the vppsb creates the interface with the vppX name"。インタフェース作成時の `--no_vppsb` オプションは「VPPSB will not create Linux interface for it」）。
3. FRR は Linux 側だけで動く。OSPF／BGP のパケットは tap 経由で FRR に届き、zebra は学習経路を通常どおり netlink で Linux カーネル FIB に入れる（宛先は vppX インタフェース）。
4. VPPSB の netlink プラグインが、その vppX 宛の netlink メッセージ（リンク／アドレス／経路／近隣）を横取りして VPP の FIB にプログラムする。だから agent のコードには VPP へ経路を書く処理が無く、逆に「start-router 中に Linux 側の古い経路情報で VPP FIB が汚染される」ことを心配するコメントが fwrouter_api.py に残っている（同期が自動で起きる前提の記述）。
5. agent 自身も静的経路や条件付き経路は pyroute2 で Linux FIB に直接入れる（fwroutes.py。プロトコル番号表に 11='zebra' を持ち、FRR 由来の経路と自分の経路を区別して読む）。これらも同じ netlink 横取りで VPP に届く。Backend の get-device-routes は fwfrr.py が FRR の見た経路を JSON で読んで返す。

つまり従来方式は「制御プレーンは Linux に置き、netlink をデータプレーンへの境界にする」設計で、linux-cp はまさにこの VPPSB 方式の上流・保守版の後継にあたる。reflexion で linux-cp を採るのは新しい発明ではなく、従来方式の正統な再実装になる。

## zebra-rs の netlink 挙動（ソース確認済み）

- 経路インストールは自前 fork の rtnetlink クレート経由の通常の netlink で、`msg.header.protocol = RouteProtocol::Zebra` を付けてカーネル FIB に入れる（zebra-rs/src/fib/netlink/handle.rs）。FRR の zebra と同種の、完全に標準的な netlink 市民。
- 自分も RTMGRP_LINK／IPV4_ROUTE／IPV6_ROUTE／IFADDR／NEIGH 等のマルチキャストを購読し、起動時にダンプして既存状態を取り込む。linux-cp が作る tap（vppX）とアドレス複製は、FRR の場合と同じく通常の Linux インタフェースとして見える。
- したがって **zebra-rs の経路も linux-cp の netlink リスナがそのまま VPP に伝達できる**。制御プレーンを FRR から zebra-rs に替えても伝達方式は変えなくてよい。

## linux-cp 採用時の懸念と潰し方

1. **nexthop オブジェクトと SRv6 encap の経路**: zebra-rs は RTM_NEWNEXTHOP（ネクストホップオブジェクト）や seg6 encap 付き経路も入れられる（netlink-packet-route の seg6 ブランチが証拠）。linux-cp の変換対応はこの辺が薄く、対象外の経路は VPP に写らない可能性がある。flexiWAN 仕様の範囲（トンネル／インタフェース宛の通常 IP 経路）では踏まないが、zebra-rs の SRv6 機能を VPP プレーンで使う場合は要検証。
2. **二重プログラミングの禁止**: zebra-rs の cradle tee（eBPF マップへの gRPC 書き込み）と linux-cp 経由の VPP 書き込みを同時に有効化すると、同じ経路が2つのデータプレーンに流れて事故る。データプレーンは排他選択とし、VPP プレーン選択時は cradle を無効化する（§5.30 の選択式設計に組み込む）。
3. **経路の出所分類**: linux-cp は netlink 経路の protocol で FIB ソースを分ける（手動 vs 動的プロトコル）。zebra-rs も FRR も proto=zebra で入れるため扱いは同一で問題なし。
4. **VPP の版**: linux-cp は上流 VPP 22.02 以降の標準プラグイン。Ubuntu 26.04 で使う VPP は FD.io 公式パッケージ側の版で決まるため、Phase 5 着手時に版数を固定する。
5. **VPPSB との差**: tap-inject 世代と linux-cp では、インタフェース鏡像化の作法（lcp create の明示指定、ホスト側命名）が違う。従来の vppX 命名や netplan 連携（fwnetplan 相当）は agent 側の再実装範囲になる。
