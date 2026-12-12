<!-- SPDX-License-Identifier: Apache-2.0 -->

# Phase 6 実トラフィック検証ランブック

Phase 6 は、このプロジェクトがまだ到達していない検証水準です。
実（仮想）NIC 上で、LAN 対向のある状態で、エッジが実トラフィックを
転送することの検証です。それ以前のもの（変換層フィクスチャ、抽出
VPP 相手のプラグイン制御面確認、FRR 構文受理、保守者 VM での
Ansible 収束と agent 登録）は
[compatibility.ja.md](compatibility.ja.md) の検証境界に記録済みです。
本ランブックは、[open-items.ja.md](open-items.ja.md) の実機待ち項目を
閉じるための順序付き手順集で、実行結果が後から考古学なしに記録
できるよう、各テストに「閉じる／縮小する登録簿項目」「合否基準」
「採取する証拠」を明記します。

現時点の状態：**準備済み・未実行。** 本書の記述は主張ではなく、
第9節の結果テンプレートは実行するまで空です。

全体を貫く正直さの規律は2つです。

- 設計どおり実行できないテスト（対向不在、未実装 verb、存在しない
  道具）は理由付きで **blocked** と記録し、黙って飛ばしたり部分証拠で
  合格にしたりしない。
- 実装がまだ存在しない箇所では、手順はその旨を明言し、将来の実装が
  必要とする表面の採取に留める（P6-15、P6-16 が該当）。

## 1. トポロジとアドレス計画

### 1.1 マシン

| マシン | 役割 | 仕様 |
|---|---|---|
| `edge1` | 既存の保守者エッジ VM：Edge Ansible スタック、backend、登録済み agent | Ubuntu 26.04、4 vCPU（2 vCPU では VPP ポーリングで飢餓した。4未満にしない）、8 GiB 以上、hugepages 1024 × 2 MiB |
| `client1` | **新規。** `edge1` 配下の LAN 対向 | Ubuntu 26.04、2 vCPU、2–4 GiB |
| `edge2` | **新規。** トンネル／multilink 対向エッジ、第2の登録デバイス | backend 無しの `edge1` 形、4 vCPU |
| `client2` | **新規。** `edge2` 配下の LAN 対向（トンネル遠端） | `client1` と同じ |
| `mgmt`（任意） | 管理 Ansible と aikonlee Ansible の実走用新規 VM（P6-20） | Ubuntu 26.04、2 vCPU、4 GiB |
| `impair`（任意） | WAN 経路に挿入する Linux ブリッジ VM。決定的な遅延／損失用（P6-09 品質再選択） | Ubuntu 26.04、1–2 vCPU、2 GiB、ブリッジ用 NIC 2枚 |

`edge2`/`client2` はトンネルと multilink のテストに必須です。無い場合
P6-05 と P6-08/P6-09 は単一エッジの DIA テストに縮退し、登録簿項目は
開いたままになります。物理ホストで代替も可能ですが、アドレス計画は
下記の VirtualBox 形を前提とします。

### 1.2 NIC 配置

全て virtio-net。管理 NIC は恒久的にカーネル所有とし、VPP には決して
渡しません（ベアメタルチェックが強制するのと同じ規律。ユーザーガイド
2.3節）。

`edge1`：

| NIC | VirtualBox モード | 役割 | 所有者 |
|---|---|---|---|
| NIC1 | NAT | 管理（SSH、backend 到達性） | カーネル |
| NIC2 | 内部ネットワーク `wan-a` | `edge2` への WAN リンク A | 検証プレーンに応じ VPP（DPDK）またはカーネル |
| NIC3 | 内部ネットワーク `lan1` | `client1` への LAN | VPP（DPDK）またはカーネル |
| NIC4 | 内部ネットワーク `wan-b` | `edge2` への WAN リンク B（multilink） | VPP（DPDK）またはカーネル |

`edge2` は対称形（`wan-a`、`wan-b`、`lan2`、NAT 管理）です。
`client1` は `lan1` の NIC 1枚＋任意でパッケージ導入用 NAT NIC。
**トラフィックテスト中は NAT NIC を切断／無効化**してください。
クライアントのデフォルト経路がエッジを迂回すると全結果が無効に
なります。`client2` も同様です。

元の VM 形では WAN は自宅 LAN へブリッジしていました。Phase 6 では
意図的に内部ネットワークへ移します。アドレスが決定的になり、
キャリアダウンは VirtualBox のケーブル切断で再現でき、テスト
トラフィックが自宅 LAN へ漏れません。実上流が必要な DIA テスト
（P6-03 のインターネット側）は、そのテストだけ NIC2 をブリッジに
戻すか、`edge2` の LAN を「インターネット側」とみなして NAT の
送信元書き換えをそこで確認してください（reflexion が所有するのは
後者です）。

### 1.3 アドレス（架空、全テスト共通で固定）

| セグメント | IPv4 | IPv6 |
|---|---|---|
| `lan1`（`edge1` ↔ `client1`） | `192.168.50.0/24`、エッジ `.1`、クライアント `.10` | `fd00:50::/64`、エッジ `::1`、クライアント `::10` |
| `lan2`（`edge2` ↔ `client2`） | `192.168.60.0/24`、エッジ `.1`、クライアント `.10` | `fd00:60::/64`、エッジ `::1`、クライアント `::10` |
| `wan-a`（`edge1` ↔ `edge2`） | `10.10.1.0/30`、edge1 `.1`、edge2 `.2` | `fd00:a::/64`、edge1 `::1`、edge2 `::2` |
| `wan-b`（`edge1` ↔ `edge2`） | `10.10.2.0/30`、edge1 `.1`、edge2 `.2` | `fd00:b::/64`、edge1 `::1`、edge2 `::2` |

管理アドレスは NAT/DHCP の割当どおりとし、結果テンプレートに記録
します（公開はしません）。LAN アドレスは管理ワークフロー（デバイス
インタフェース設定）で設定し、エッジ上で手作業設定はしません。
検証対象である sync エンジンを迂回するためです。クライアントは
静的アドレスで、エッジ LAN アドレスをデフォルトゲートウェイ
（v4・v6）とします。

### 1.4 トラフィックツール

両クライアントと両エッジ（カーネル側）に導入：`iperf3`、
`iputils-ping`、`mtr-tiny` または `traceroute`、`tcpdump`、`curl`。
エッジには追加で `ethtool`、`lspci`（pciutils）。ツール版数は結果
テンプレートに記録します（証拠スクリプトがパッケージ版数を採取）。

実行場所：

- `iperf3 -s` は `client2`（トンネル遠端）と副次目標として `edge2`
  の LAN アドレス。`iperf3 -c` は `client1`。
- フェイルオーバーテスト中は `client1` からタイムスタンプ付き
  `ping -D -i 0.2`。切替時間の測定はこのログから導くため、全 VM の
  NTP 同期と、ログ自体のタイムスタンプが記録であることが前提です。
- `tcpdump` は `client2`（復号側）と、カーネルプレーンのテストでは
  エッジ WAN netdev（カプセル化側）。DPDK バインド済み NIC には
  採取できるカーネル netdev が無いため、VPP 側の観測は
  `vppctl show interface` カウンタと、実装後のパケットトレース
  （P6-16）によります。

### 1.5 検証対象のソフトウェア状態

P6-01 前と、変化のたびに記録します。

- reflexion 版数（ツリーは `0.1.0` 未リリース。agent/backend
  バイナリのビルド元 git コミットを記録）。
- ピン版数（[compatibility.ja.md](compatibility.ja.md)）：
  VPP `27.02-rc0~975-g84d995637`（fdio/master daily、apt pin＋hold）、
  FRR 10.5.x（Ubuntu 26.04 アーカイブ、`10.5.1-1ubuntu4.1` を実測）、
  zebra-rs `26.12.1`、cradle-rs `1.1.10`、strongSwan/Docker/ntopng は
  opt-in のホストパッケージ。
- テスト毎のプレーン選択（`edge_control_plane`、`edge_dataplane`、
  `dpdk_mode` と agent の対応フラグ `--plane`/`--dataplane`。
  ユーザーガイド 2.1節、3節）。

## 2. 安全とロールバック

P6-01 の前に読んでください。重要な失敗様式は、テスト途中でエッジ
VM への管理アクセスを失うことです。

- **管理経路は不可侵。** NIC1（NAT）は、どのプレーン・どのテスト
  でも WAN/LAN/AF_XDP/DPDK のいずれのリストにも入れません。
  プレーン切替のたびに playbook 変数を 1.2節と照合し、適用中は
  SSH セッションをもう1本開いたままにし、VirtualBox コンソールに
  到達できる状態を保ちます（ネットワークが詰まった時の帯域外経路）。
- **スナップショット点。** `edge1`（と `edge2`）で次を取ります：
  (a) P6-01 前、登録済みの既知良好状態。(b) FRR/VPP トラフィック
  ブロック（P6-02〜P6-10）合格後、カーネルプレーンブロック前。
  (c) zebra-rs ブロック（P6-14〜P6-16）前。(d) アップグレード訓練
  （P6-19）前。(e) teardown（P6-21）前。teardown 自体が検証対象で、
  スタックを解体する想定です。名前は `phase6-<テストID>-<日付>`。
  クライアントはアドレス設定後に1回。
- **backend 状態。** 現行形では backend と DB は `edge1` 上にあります。
  P6-01 前にストアをバックアップし（SQLite 形態はユーザーガイド
  5.5節、PostgreSQL は `pg_dump`）、組織登録トークンを VM 内だけに
  ない場所へ記録してください。実行中に backend を失うと以降の全
  テストのデバイス状態が無効になります。
- **詰まったエッジの復旧。** 段階順に：
  1. `reflexion-agent rollback`（前回設定スナップショット。
     ユーザーガイド3節）。
  2. コンソールから `systemctl stop reflexion-agent vpp`
     （データプレーン停止、ホストは保持）。
  3. `fwkill`（Edge Ansible が導入）で素の netplan へ戻す。
  4. 同じ `vpp_pci_devices` リストで
     `ansible-playbook -i inventory teardown.yml`
     （DPDK NIC をカーネルドライバへ戻す。P6-21 の主題でもあり、
     早期使用は可。記録すること）。
  5. VirtualBox スナップショット復元。VM 上の証拠も巻き戻るため
     最終手段です。管理経路が生きていれば先に証拠バンドルを
     持ち出してください。
- **変更は一度に1つ。** プレーン切替、playbook 再実行、設定投入は
  別々の手順とし、間に証拠採取を挟みます。変数を2つ変えたテストは
  何も閉じない証拠しか生みません。

## 3. 証拠の規律

各テストは、触れたマシン毎の証拠バンドルで終えます。

```sh
sh scripts/phase6-evidence.sh P6-07 ~/phase6-results
```

スクリプト（[../scripts/phase6-evidence.sh](../scripts/phase6-evidence.sh)）
は版数／ピン、サービス状態、上限付きジャーナル、agent 状態、
カーネルのアドレス／経路／ルール、nftables、tc、PCI／ドライバ
状態、hugepages、そして存在すれば VPP のインタフェース／FIB／
fwabf／LAN-NAT 状態、FRR と zebra-rs の実行中設定、swanctl と
Docker の状態を採取し、`SHA256SUMS` で封をして tar 化します。
秘密情報は構造上採取しません（`identity.json`、環境ファイル、鍵は
対象外）。アドレスとホスト名は意図的に含まれるため、共有前には
確認してください。

バンドルに加え、各テストは固有の採取物（`-J` の iperf3 JSON、
タイムスタンプ付き ping ログ、カウンタの前後ペア）を列挙します。
カウンタ証拠は常に**ペア**です。採取→トラフィック→再採取。
単一スナップショットは増減について何も証明しません。

結果は第9節テンプレートにテスト毎1行で記録し、そこから登録簿と
互換マトリクスへ反映します（第10節）。生バンドルは実行記録と共に
保管し、本リポジトリにはコミットしません。

## 4. 準備

### P6-01 — ラボ構築とベースライン

- **項目：** 直接は無し。全テストの前提。ED-02h（実 26.04 VM での
  Edge Ansible 通し。初回は 2026-12-05）を部分的に果たします。
- **手順：**
  1. `client1`、`edge2`、`client2` を 1.1/1.2節どおり構築。
     クライアント静的アドレスとゲートウェイ設定（1.3節）、
     クライアント NAT NIC 無効化。
  2. `edge1` スナップショット（点 (a)、第2節）。backend ストアの
     バックアップ。
  3. `edge1` で 1.2節配置の Edge Ansible を再実行
     （`edge_control_plane: frr`、`edge_dataplane: vpp-dpdk`、
     `dpdk_mode: vm-nic`、`vpp_pci_devices` は WAN-A/LAN/WAN-B の
     PCI アドレス）。`edge2` も同様。収束と冪等性（2回目は無変更）
     を確認。
  4. `edge2` を同一組織の第2デバイスとして登録（ユーザーガイド
     3節）、両デバイスを承認し、フロントエンドと接続性
     ダッシュボードで接続中を確認。
  5. LAN インタフェースと WAN アドレスを管理ワークフローで設定・
     適用。両 agent の適用済み設定版数が進むことを確認
     （`reflexion-agent status`）。
  6. ベースライン採取：4マシン全ての証拠バンドル、静止時の
     `vppctl show interface` カウンタ、クライアント→エッジ LAN の
     ping（v4・v6）。
- **合格：** 両デバイスが登録・承認・接続済み、適用版数が最新、
  playbook 冪等、クライアントがエッジ LAN アドレスへ v4・v6 で
  ping 可能。
- **証拠：** バンドル、playbook 出力（2回分）、接続性
  ダッシュボードのスクリーンショット、ベースラインカウンタ。

## 5. VPP+DPDK / FRR ブロック（既定プレーン）

### P6-02 — DPDK PMD バインド

- **項目：** ED-02c。
- **手順：** `edge1`/`edge2` でデータ NIC 3枚の `lspci -k`、
  `vppctl show hardware-interfaces`、`vppctl show interface`、
  `grep HugePages /proc/meminfo`。`edge1` を再起動して繰り返し
  （バインドと hugepages が unit 順序で再起動を生き延びること）。
- **合格：** WAN/LAN NIC が `vfio-pci`、管理 NIC がカーネル
  ドライバ（`virtio_net`）、VPP インタフェースがリンクアップ、
  hugepage 予約あり、再起動後も全て成立し、agent が操作なしで
  再接続・再適用する。
- **証拠：** 再起動前後のバンドル、`lspci -k` 出力、unit 順序
  （VPP → FRR → agent）を示すジャーナル抜粋。

### P6-03 — LAN クライアントトラフィック：転送・NAT・firewall

- **項目：** ED-02a（転送／NAT 半分）。
- **手順：**
  1. DIA 構成：`client1` → `client2` LAN へ WAN-A 経由ルーティング
     （トンネル無し）、`edge1` で LAN NAT（masquerade）。
     iperf3 client1→client2、TCP・UDP、双方向。ping v4。
  2. 送信元書き換えの観測：`client2` の tcpdump で送信元が
     `192.168.50.10` でなく `edge1` の WAN-A アドレスであること。
  3. firewall：LAN からの iperf3 ポート（または ICMP）を拒否する
     ポリシーを追加・適用し、トラフィックが失敗すること。
     ポリシー削除で回復すること（フロントエンドのフィールド
     エディタで編集。ユーザーガイド4節）。
  4. カウンタペア：各脚の前後で両エッジの
     `vppctl show interface`。
- **合格：** iperf3 が双方向完了し、混雑のない仮想リンクで再送が
  ゼロないし僅少。NAT 書き換え観測。拒否ポリシーで遮断、削除で
  回復。カウンタが期待インタフェースでのみ増える。
- **証拠：** 脚毎の iperf3 `-J` JSON、書き換え送信元を示す
  tcpdump 抜粋、カウンタペア、適用ポリシー文書。

### P6-04 — IPv6 転送

- **項目：** ED-02a（IPv6 半分）。
- **手順：** P6-03 脚1を IPv6 で繰り返す
  （`fd00:50::10` → `fd00:60::10`）。ping6、iperf3 `-6`。
  前後で両エッジの `vppctl show ip6 fib`。
- **合格：** IPv6 トラフィックが端到端で転送され、FIB が設定
  アドレスと一致し、v6 失敗を v4 フォールバックが隠していない
  （採取物が線上の v6 を証明する）。
- **証拠：** iperf3 JSON、ping6 ログ、FIB 採取、tcpdump 抜粋。

### P6-05 — トンネルトラフィック

- **項目：** ED-02a（トンネル半分）。
- **手順：**
  1. 管理ワークフローで WAN-A 上に `edge1`↔`edge2` トンネルを
     設定（現行設定モデルが既定とするトンネル種別。どれかを
     記録）。`lan1`↔`lan2` をそこへ向ける。
  2. iperf3＋ping 双方向 v4。トンネル形式が運ぶなら v6 も
     （答えはどちらでも記録）。
  3. カプセル化が実在することの確認：DPDK NIC 上には tcpdump
     できるカーネル側が無いため、カウンタ会計で確認します。
     両エッジのトンネルインタフェースカウンタがトラフィック量
     だけ増え、トンネル（またはその経路）を外すと経路が壊れる
     こと。線形式の採取はカーネルプレーン反復（P6-12）で行います。
  4. トンネル統計：backend 統計応答とトラフィックダッシュボード
     でトンネルのレートが動くこと（トンネルについての「カウンタ
     ゼロ」ギャップを閉じる）。
- **合格：** トラフィックがトンネル経由でのみ通り（外すと壊れる）、
  トンネルカウンタが比例して増え、統計／ダッシュボードに反映。
- **証拠：** カウンタペア（物理＋トンネル）、iperf3 JSON、
  統計／ダッシュボード採取、トンネル文書。

### P6-06 — LAN-NAT 1:1 の実トラフィック

- **項目：** ED-02a（LAN-NAT 脚。ED-03 解決のプラグイン半分）。
- **手順：**
  1. `client1` の LAN-NAT 1:1 マッピング
     （`192.168.50.10` ↔ WAN 側アドレス）を管理ワークフローで
     設定・適用。
  2. `edge1` で `vppctl show reflexion-lannat`（ルール存在）と
     `vppctl show features ip4-unicast`（ノード順
     `acl-plugin-in-ip4-fa` → `reflexion-lannat` → `ip4-lookup`）。
  3. 双方向トラフィック（外向き iperf3 client1→client2、
     `client2` からマッピングアドレスへの内向き接続開始）。
     `client2` の tcpdump でマッピング済み送信元、`client1` の
     tcpdump で戻りが逆変換されて届くことを確認。
  4. ポリシー削除・適用。`show reflexion-lannat` が空へ収束し、
     内向き開始が失敗すること。
- **合格：** 双方向 1:1 変換、アーク順序が設計どおり、削除で空へ
  収束。
- **証拠：** 前／中／後の `show reflexion-lannat`、フィーチャ
  アーク採取、tcpdump 抜粋、iperf3 JSON。

### P6-07 — VPP プレーンの QoS（適用済み部分集合）

- **項目：** ED-02a（QoS 脚）。範囲は適用済み部分集合のみ：
  分類、DSCP マーキング、inbound ポリシング。outbound 階層
  スケジューリングは VPP プレーンでは計数開示で未適用です
  （互換マトリクス）。本テストをその検証として記録しては
  いけません。
- **手順：**
  1. アプリケーション識別＋QoS ポリシーで iperf3 フローを分類・
     適用。プラン注記が outbound スケジューリング行を黙って
     落とさず開示として数えていることを確認（agent ジャーナル／
     適用プラン）。
  2. DSCP：`client2` の tcpdump で、分類フローに期待 DSCP
     マークがあり、未分類フローに無いこと。
  3. inbound ポリシング：リンクレート未満の inbound 上限を設定。
     `client1` 向け iperf3 が上限で飽和し（±10%）、上限除去で
     線速度に戻ること。
- **合格：** 分類どおりのマーク有無、ポリサが設定レートで制限、
  開示注記あり。
- **証拠：** tcpdump DSCP 抜粋、上限有無の iperf3 JSON、
  プラン注記採取。

### P6-08 — multilink 転送とカウンタ

- **項目：** ML-01（転送／カウンタ／強制方向）、ED-02b。
- **手順：**
  1. 両 WAN アップ。両経路にパス ラベル、`lan2` 宛の経路選択
     ポリシー（priority グループ、WAN-A 先・WAN-B 後）を適用。
  2. `edge1` で `vppctl show fwabf policy`、`show fwabf label`
     （ポリシー attach 済み、ラベル存在）。
  3. トラフィック client1→client2（iperf3＋ping）。カウンタペア：
     fwabf ポリシー／ラベルカウンタ
     （matched/applied/dropped/fallback）と物理インタフェース。
     トラフィックは WAN-A のみから出ること。
  4. 強制方向：逆向き（client2→client1 開始）は `edge2` の
     ポリシーに独立に従い、`edge1` のポリシー変更が `edge2` の
     送出を動かさないこと。
  5. load-balancing 変種：グループを load-balancing に切り替え、
     並行 iperf3（`-P 8`）で両 WAN がトラフィックを運ぶこと
     （パケット単位選択が VPP 形式の主張。配分を記録）。
- **合格：** カウンタがゼロから期待バケットで増え、送出が
  ポリシーに従い、方向独立性が成立し、load-balancing が両リンク
  を使う。
- **証拠：** 脚毎前後の fwabf show、インタフェースカウンタペア、
  iperf3 JSON。

### P6-09 — multilink フェイルオーバと品質再選択

- **項目：** ML-01（フェイルオーバ／品質）、ED-02b、ML-04
  （観測脚。P6-10 参照）。
- **手順：**
  1. **キャリアダウン切替（計時）。** タイムスタンプ付き連続 ping
     client1→client2（`ping -D -i 0.2`）＋長時間 iperf3。
     VirtualBox で `edge1` NIC2 のケーブルを切断（WAN-A）。
     記録：切断時刻、WAN-A 経由の最終成功 ping、WAN-B 経由の
     最初の成功 ping（経路はインタフェースカウンタで確認）、
     iperf3 の挙動（停止かリセットか）。再接続し、フェイル
     バック挙動（即時／減衰／無し。実装の実挙動をそのまま記録）。
  2. **品質駆動の再選択。** 決定的な劣化投入が必要です。WAN-A
     経路に `impair` ブリッジ VM を挿入し
     `tc qdisc add dev <wan-a側> root netem delay 400ms loss 5%`
     （既定プロファイル上限超。ユーザーガイド 4.1節）を適用、
     ポリシーは link-quality グループ。トラフィックが有界時間内に
     WAN-B へ再選択されること（時間を記録。適格性は連続3回評価で
     反転）。劣化除去後の戻り、または戻らないことも記録。
     劣化 VM が無い場合、この脚は合格ではなく **blocked** です。
     プラグイン CLI（`fwabf quality …`）での品質値注入は選択器を
     動かしますが計測経路を証明しないため、明示的にラベルした
     部分代替としてのみ記録します。
  3. **IPv6 multilink**（reflexion 拡張）：IPv6 トラフィックと
     ip6 attach ポリシーで脚1を繰り返し。
     `vppctl show fwabf policy6` / `label6` 採取。
  4. **ポリシー毎品質オーバーライド**（拡張）：一方のポリシーの
     上限を締めて劣化リンクをそのポリシーでのみ不適格にし、
     既定の他方ポリシーは使い続けること。
     `vppctl show fwabf quality-requirements` 採取。
- **合格：** 計測された中断時間で切替完了（数値を報告。事前目標は
  無く、初回実行がベースラインを確立します。数秒を超える中断は
  合格でなく所見）、品質劣化でトラフィックが移動、IPv6 形式が
  IPv4 と同様、オーバーライドがポリシー単位に効く。
- **証拠：** 各事象を跨ぐタイムスタンプ付き ping ログ、経路変更を
  証明するカウンタペア、fwabf show 採取、使用した劣化コマンド、
  計測中断時間。

### P6-10 — プラグインスループット／Mutex 観測

- **項目：** ML-04（観測のみ。項目は競合が見えるかで閉じる／
  開いたままかが決まります。解除条件どおり）。
- **手順：** P6-08/P6-09 トラフィック中に、並行ストリーム数と
  パケットサイズを増やして iperf3（UDP 小パケットで pps 圧力：
  `iperf3 -u -l 256 -b 0`）。達成スループット／pps、VPP worker
  CPU（`vppctl show runtime`、ホスト `top`/`mpstat`）、
  スループットがストリーム数で伸びるか早期に頭打ちかを記録。
  同経路でポリシー attach 有無を比較。
- **合否：** 事前条件なし。成果物は条件付き（vCPU、パケット
  サイズ、ストリーム数）測定表です。単一 Mutex に帰属できる
  頭打ちが見えれば ML-04 は数値付きで開いたまま、転送が先に
  NIC/VM 律速なら「プラットフォーム上限以下では測定不能」として
  同じ数値で閉じられます。
- **証拠：** 段毎の iperf3 JSON、`show runtime` 採取、CPU 使用率
  記録。

### P6-11 — FRR ライブデーモン挙動

- **項目：** ED-14、ED-02d、ED-02e。
- **手順：**
  1. FRR プレーン適用状態（WAN-A 上のエッジ間 OSPF＋静的経路）で
     `edge1` にて `vtysh -c 'show running-config'`、
     `vtysh -c 'show ip ospf neighbor'`、
     `vtysh -c 'show ip route'`。生成設定がデーモンの実行設定で
     あること、OSPF 隣接が Full、経路がカーネル FIB と VPP
     （`vppctl show ip fib`、linux-cp 経路）に見えること。
  2. 管理ワークフローで設定変更（静的経路の追加／削除、OSPF
     パラメータ変更）・適用・再読み戻し。デーモン再起動なしで
     実行設定が追随すること。
  3. `FRR_NAME_PREFIX` 確認（ED-02e）：実行設定内の生成
     route-map/prefix-list 名に想定の `"flexiwan"` プレフィックス
     があり、ライブデーモンが生成どおり受理・保持するか記録。
  4. BGP 脚：edge1↔edge2 の BGP セッションを設定し LAN
     プレフィックスを広告。`vtysh -c 'show bgp summary'` が
     Established でプレフィックス交換を確認。agent の
     `get-bgp-status` 読み取り（フロントエンドのデバイス BGP
     表示）が `{}` でなくライブサマリを返すこと。
- **合格：** 生成設定がライブ適用・読み戻しでき、隣接／セッション
  状態が健全、変更が収束、BGP 読み取り verb が実データを返す。
- **証拠：** 変更前後の vtysh 採取、FIB 採取、フロントエンド
  BGP 表示採取。

## 6. カーネルプレーンブロック

先にスナップショット点 (b)。`edge_dataplane: kernel` で `edge1`
（テストが必要とする場合は `edge2` も）を切り替え、playbook 再実行、
agent `--dataplane kernel`、プレーン変更時の full sync（ユーザー
ガイド 5.1節）。管理 NIC は終始不触です。

### P6-12 — カーネルプレーン：トンネル、NAT/firewall、tc HTB、multilink 操舵

- **項目：** ED-02a のカーネルプレーン脚（互換マトリクスは
  カーネル描画検証済み、ライブ挙動は ED-02 と記載）。
- **手順：**
  1. **トンネル＋線形式。** VXLAN（設定すれば GRE+xfrm も）
     トンネル edge1↔edge2、トラフィック client1↔client2。
     エッジ WAN netdev の tcpdump で線上のカプセル化を証明
     （DPDK プレーンでは得られない採取）。
  2. **NAT/firewall。** P6-03 の NAT 送信元と拒否ポリシー脚を
     繰り返し。`nft list ruleset` に `reflexion` テーブルが
     それらを運ぶこと。
  3. **tc HTB QoS。** QoS ポリシー適用。
     `tc qdisc/class/filter show dev <wan>` に HTB ツリー。
     上限クラスの iperf3 がクラスレートで飽和。バルクフローが
     リンクを飽和させる間、realtime クラスフローの遅延が有界に
     保たれること（ポリシー有無での ping RTT）。
  4. **multilink 操舵。** 経路選択ポリシー適用。`ip rule show` に
     優先度20000番台の agent 所有ルール、
     `ip route show table 200`（以降）に操舵テーブル。
     トラフィックが選択リンクに従うこと。WAN-A ケーブル切断で
     WAN-B へ再操舵し、P6-09 と同様に計時 ping。
     load-balancing グループは ECMP として描画（フロー
     ハッシュ配分を記録。開示済みの意味差）。
- **合格：** 各脚が VPP 対応物と同様に振る舞い、開示済みの差異2件
  （ECMP フローハッシュ、wan-rx は計数のみ）が驚きでなく文書
  どおりに観測される。
- **証拠：** tcpdump カプセル化抜粋、nft/tc/ip-rule 採取、
  iperf3 JSON、再操舵の計時 ping ログ。

### P6-13 — strongSwan IKEv2 ネゴシエーション

- **項目：** ED-02（IKEv2 脚。互換マトリクス：26.04 でのライブ
  ネゴシエーション未実施）。
- **前提：** 両エッジで `edge_strongswan: true`、カーネル
  （または cradle）プレーン。strongSwan はカーネル系 IKEv2 形式
  です。VPP プレーンの ikev2 プラグインは別脚（手順4）。
- **手順：**
  1. 管理ワークフローで IPsec ピアを設定（まず PSK 形式。時間が
     許せば証明書形式も。どちらかを記録）。適用。
  2. `swanctl --list-conns` に描画された接続
     （`/etc/swanctl/conf.d/reflexion.conf`、0600）、
     `swanctl --list-sas` に IKE SA 確立と期待トラフィック
     セレクタの CHILD SA。
  3. IPsec トンネル経由で client1↔client2 トラフィック。
     WAN netdev の tcpdump が平文でなく ESP。`--list-sas` の
     バイトカウンタが増えること。
  4. VPP プレーン脚（別適用、VPP データプレーン）：VPP ikev2
     プラグインで同一ピアへ IKEv2 トンネル。SA 確立と replay
     窓 CLI 状態（512。ED-03 解決の記録どおり）を記録。既知の
     残存制限（SA 寿命は相手主導、PFS は主導側で強制不可）は
     ここで再論しません。テストは挙動を記録します。
  5. 再鍵／撤去：ピア削除・適用。SA が消えるか、charon 再起動
     まで残る（文書化済みの swanctl unload 無し挙動）か、
     実際に起きた方を記録。
- **合格：** 両形式で IKE+CHILD SA が確立し、線上が ESP、
  カウンタが増え、削除挙動が文書と一致。
- **証拠：** swanctl 採取、tcpdump ESP 抜粋、iperf3 JSON、
  VPP ikev2 show 採取。

## 7. zebra-rs ブロック

先にスナップショット点 (c)。

### P6-14 — zebra-rs apt 導入の通し

- **項目：** ED-05、ED-02g。
- **手順：** 新規エッジ VM（または zebra 導入前スナップショットに
  戻した `edge2`）で `edge_control_plane: zebrars` の Edge
  Ansible を実行。playbook の keyring＋deb822＋pin の流れが、
  手作業ダウンロードの `.deb` 無しに、apt 自身でプロジェクトの
  apt リポジトリから zebra-rs `26.12.1`（cradle プレーン選択時は
  cradle-rs `1.1.10` も）を取得すること。後に
  `apt-cache policy zebra-rs cradle-rs`。pin が
  `apt-get upgrade --dry-run` に対して保持されること。
- **合格：** apt がピン版数を単独で導入し、pin がアップグレード
  dry-run を生き延び、zebra-rs サービスが稼働。
- **証拠：** playbook 出力、`apt-cache policy` 採取、サービス状態。

### P6-15 — zebra-rs 静的経路超のライブ読み戻し、BGP 読み取り表面

- **項目：** ED-04、ED-02f。AG-09（zebra-rs BGP 半分。表面採取
  のみ。下記）。
- **手順：**
  1. agent を `--plane zebrars` に。管理ワークフローで順に適用：
     静的経路（既知良好ベースライン）、OSPF、ピアへの BGP
     セッション、prefix-set／ポリシー構成。各適用後に
     `vtyctl vtysh -c 'show running-config'` 読み戻しが文書の
     正規化行を含むこと（agent 自身がこれを検証し、無ければ
     適用を失敗させます。テストは agent の判定が実態と一致する
     ことを確認）、加えてデーモン状態（隣接／セッション）と
     カーネル FIB。
  2. 写像不能ノブ（send-community、keepalive、multipath-relax、
     priority、カスタム行、route-map 再配布）はプラン注記に
     数えられます。注記がそれらを名指しし、他に黙って消えた
     ものが無いことを確認。
  3. **AG-09 表面採取：** BGP Established 状態で検証済み読み取り
     表面を探索：`vtyctl --help`、候補
     `vtyctl vtysh -c 'show bgp summary'`（提供されれば JSON
     変種も）。正確なコマンドと出力形状を記録。このプレーンで
     agent の `get-bgp-status` は依然 `{}` を返します。
     **未実装**のため、この脚では AG-09 は閉じません。実装が
     必要とする検証済み表面を生むものです。その旨を記録。
- **合格：** OSPF/BGP/ポリシー YAML がライブ適用・読み戻しでき、
  注記が落としたノブを全て説明し、BGP 読み取り表面が逐語採取
  される。
- **証拠：** 手順毎の読み戻し採取、プラン注記採取、vtyctl 表面の
  トランスクリプト。

### P6-16 — VPP パケットトレース：手順検証

- **項目：** AG-09（トレース半分。手順採取のみ）。
- **実態確認：** VPP プレーンの `get-device-packet-traces` は現状
  設計として `err("packet traces not implemented")` を返します。
  実装にはライブ検証済みの add/show/clear 手順と帯域外収集設計が
  必要です（トレース待ちは同期チャネルハンドラ内では実行不可）。
  本テストは手順を手作業で検証し、実装が事実の上に建つように
  します。
- **手順：** `edge1`（VPP プレーン、P6-03/P6-08 形のトラフィック
  稼働中）で、ピン版数ビルド上の正しいトレースコマンドを確定
  します。候補形 `vppctl trace add <node> <count>`、トラフィック
  生成、`vppctl trace show`、`vppctl trace clear`。このビルドに
  存在するノード名（`vppctl show node`／グラフ）、出力形式、
  収集のブロック時間、トラフィック無し時の挙動を記録。
  フロントエンドのトレース表示が現状名指しエラーを出すことを
  確認。
- **合格：** 実出力付きの動作する記録済みトレース手順、または
  ピン版数ビルドのトレース表面が異なるという記録済み所見
  （トランスクリプト付き）。AG-09 トレース半分は、この証拠の
  上に verb が実装され再テストされて初めて閉じます。本テスト
  単独では閉じません。
- **証拠：** vppctl 全トランスクリプト、トレース出力サンプル、
  フロントエンドエラー採取。

## 8. アプリケーション、アップグレード、Ansible 実走

### P6-17 — Docker アドオンのライブ起動（remotevpn 形式）

- **項目：** ED-02（アプリケーション脚。互換マトリクス：実
  Docker/ntopng 起動は実ホスト確認項目）。
- **前提：** `edge1` で `edge_docker: true`。
- **手順：** 管理ワークフロー（app store 購入／`add-app-install`
  ジョブ経路）でコンテナ形式アプリケーションを導入。agent が
  コンテナを取得／起動し（`docker ps`、イメージ存在）、設定を
  注入し、ネットワークを配線し、ライフサイクル状態を報告する
  こと。アプリケーション機能をスモーク水準で実行（リモート
  アクセス VPN 形式なら、クライアントが接続して `client1` の
  LAN アドレスへ到達）。アンインストールし、コンテナと配線が
  除去されること。
- **合格：** ライフサイクル（導入→稼働→機能→除去）がジョブ経路で
  完了し、各段で状態が報告される。
- **証拠：** 段毎の docker 採取、ジョブ記録、機能スモーク出力、
  ジャーナル抜粋。

### P6-18 — ntopng ホスト常駐アドオン

- **項目：** ED-02（アプリケーション脚）。
- **前提：** `edge_ntop: true`（PF_RING DKMS＋ntopng は playbook が
  ホスト側で維持。agent は apt 導入しません）。VM が強制する場合は
  ユーザーガイドの Secure Boot／DKMS 注意を参照。
- **実態確認：** fork backend には monitorntop ロジックが無く
  ジョブ自体を送ってこないため、管理ワークフローでは現状この
  アドオンを起動できません。実行可能な経路は agent 側です。
  `reflexion-agent cli -f requests.json`（ユーザーガイド3節）で
  導入リクエストセットを注入してライフサイクル＋tap 配線を検証
  するか、backend 半分のブロックとして記録するか。どちらでも
  明言して記録します。cli 注入の実行は agent 半分のみを証明
  します。
- **手順：** `edge_ntop: true` で playbook 実行。PF_RING モジュール
  ロード（`lsmod`、`dmesg` 末尾）と ntopng サービス状態を確認。
  アプリケーション導入を注入。agent が tap を起動／配線し、
  iperf3 実行中に ntopng が LAN トラフィックを見ること（UI または
  カウンタ）。アンインストールで綺麗に除去。パッケージ不在時の
  挙動：パッケージの無いホストでは、agent は導入を試みず名指し
  エラーにすること。
- **合格：** モジュール＋サービス＋tap＋観測トラフィック、または
  正確に記録されたブロッカー（DKMS ビルド失敗、backend 経路
  不在）とトランスクリプト。
- **証拠：** lsmod/dmesg/サービス採取、注入リクエスト／応答、
  ntopng トラフィック証拠、ジャーナル抜粋。

### P6-19 — 初回ライブ agent アップグレード＋強制ロールバック訓練

- **項目：** OP-09（ライブ実行半分。ホスト OS アップグレードは
  いずれにせよ開いたまま）。
- **前提：** アップグレード元／先のリリース tarball ペア。初回
  タグが存在するまで（OP-07 残件）は、`scripts/package-release.sh`
  で版数付きエッジ tarball を2つローカルビルドし（実行中版数と
  ローカルで上げた版数）、ローカルリリースベースから配信します
  （指示内 `releaseBase` またはデバイスの
  `REFLEXION_RELEASE_BASE`。ユーザーガイド 5.4節）。先に
  スナップショット点 (d)。
- **手順：**
  1. **正常系。** アップグレードスケジュールを投入
     （`POST /api/devices/<id>/upgdSched` に `version`＋tarball の
     `SHA256SUMS` 項目の `sha256`）。観測：ダウンロード、
     チェックサム検証、配置バイナリの `--version` 確認、
     `current` 差し替え、launcher 再起動、ヘルスウィンドウ
     （`edge_upgrade_health_secs`、既定300）内の再接続、
     `upgrade.json` 履歴、ローカル UI Home 行、デバイス文書
     `upgrade` フィールド。再起動を跨ぐトラフィック（ping）
     中断を計測。
  2. **チェックサム拒否。** 誤った `sha256` でスケジュール。
     agent が拒否し、旧バイナリで稼働を続け、拒否を監査する
     こと。
  3. **強制ロールバック。** 再接続できない agent の tarball へ
     スケジュール（例：壊れた broker 既定でビルド、または
     ヘルスウィンドウ中に backend ポートを遮断）。launcher が
     操作なしで `previous` を復元・再起動し、デバイスが旧版数で
     再接続し、監査に rolled-back が残ること。
  4. **ダウングレード拒否**（強制なし）。訓練でフリートを元版数に
     戻すなら強制ダウングレードが成功すること。
- **合格：** 4挙動全てが設計どおり、各段で監査証跡が完全、
  取り残されたデバイス無し、中断時間が記録される。
- **証拠：** 脚毎の `upgrade.json`、ジャーナル抜粋、前後の
  レイアウト一覧（`versions/`、`current`/`previous` リンク）、
  再起動を跨ぐ ping ログ、スケジュール要求／応答ペア
  （チェックサムは公開情報。トークンは伏せる）。

### P6-20 — 管理／参照 Ansible の実走

- **項目：** OP-03（aikonlee 参照 Ansible）と、登録簿 BE-05 付録行に
  残件として記録された管理 Ansible 初回実走（これは OP-03 では
  ありません。OP-03 は Node 参照環境です。両者とも新規 VM が要る
  ためここで一緒に実行します）。
- **手順：**
  1. `mgmt`（新規 Ubuntu 26.04）で `ansible/management/setup.yml`
     を通し実行。backend サービス稼働、プレースホルダ秘密鍵
     assert の証明（プレースホルダで1回実行し play が失敗する
     こと、次に実値で成功）、フロントエンド配信、エッジがそこへ
     登録できること（`edge2` を一時的に向けるか使い捨てデバイスを
     登録）、冪等な再実行。
  2. 第2の新規 VM（または戻した `mgmt`）で aikonlee
     `setup-26.04.yml` 通し実行。Node スタックが配信し、
     reflexion agent がそこへ登録できること（相互接続形）。
     次に `teardown.yml` で綺麗な除去を確認。aikonlee playbook は
     本リポジトリ外（保守者ツリーの `ansible/aikonlee/`）に
     あります。実行元の状態を記録してください。
- **合格：** 両 playbook がライブ収束し、assert が設計どおり発火し、
  teardown が setup の作成物を除去。
- **証拠：** playbook 出力、サービス状態、登録証明、teardown 出力。

### P6-21 — Edge teardown 実走（最後）

- **項目：** OP-04。
- **前提：** 他のエッジテストが完了または明示的に放棄済み、証拠を
  VM 外へコピー済み、スナップショット点 (e)。
- **手順：** 同じ `vpp_pci_devices` リストで `edge1` に
  `ansible-playbook -i inventory teardown.yml`。確認：サービス
  停止と unit 除去、DPDK NIC がカーネルドライバへ復帰
  （`lspci -k`）、agent レイアウト／状態が playbook 文書どおりに
  扱われる、管理 SSH が終始無事、ホストが素の netplan
  ネットワーキングへ復帰（`fwkill` 相当）。次に `setup.yml` を
  1回再実行してサイクル再現性を証明するか、しない理由を記録。
- **合格：** teardown 完了、NIC がカーネルへ復帰、管理アクセスを
  一度も失わず、状態が文書と一致。
- **証拠：** playbook 出力、前後の `lspci -k`、サービス／unit
  一覧、ジャーナル抜粋。

## 9. 結果記録テンプレート

実行毎、テスト毎に1行。この表を実行記録（証拠バンドルと共に保管する
日付付きファイル）へコピーしてください。結果を本ランブックへ
編集してはいけません。

実行ヘッダ（実行毎1回）：

| フィールド | 値 |
|---|---|
| 日付／実施者 | |
| reflexion コミット（agent/backend ビルド元） | |
| reflexion 版数／プロトコル／golden master リビジョン | `0.1.0` / `6.5.1` / `6.5.1-reflexion.1`（変われば更新） |
| 観測ピン | 導入済み VPP / FRR / zebra-rs / cradle-rs 版数 |
| VM 形状 | マシン毎 vCPU/RAM、VirtualBox 版数 |
| 取得スナップショット名 | |

テスト毎：

| テスト | 日付 | プレーン（制御 × データ） | 結果（pass / fail / blocked） | 主要測定値 | 証拠バンドル | 登録簿への効果 |
|---|---|---|---|---|---|---|
| P6-01 | | | | | | |
| P6-02 | | | | | | |
| … | | | | | | |

「登録簿への効果」は記録時点で登録簿自身の言葉で書きます。例：
「ED-02c クローズ」「ML-01 は品質再選択へ縮小（劣化 VM 不在）」
「AG-09 不変——表面採取済み、実装依然必要」。fail は所見と生む
フォローアップ項目を、blocked はブロッカーを記録します。測定値には
条件（パケットサイズ、ストリーム数、vCPU）を付けます。条件の無い
数値は測定ではありません。

## 10. 結果の反映

実行後（部分実行も記録します）：

1. [open-items.ja.md](open-items.ja.md) と英語版を更新：結果表の
   登録簿効果欄どおり各項目を閉じる／縮小し、実行日と証拠所在を
   引用。件数は項目が実際に閉じた時だけ変わります。
2. [compatibility.ja.md](compatibility.ja.md) と英語版を更新：
   検証境界節とプレーン／機能表の主張を「未検証」から、日付と
   条件付きの測定済み記述へ移します。証拠が示す範囲を超えません。
3. 利用者から見える主張が変われば CHANGELOG `[Unreleased]` に
   項目を追加（changelog 自身の規律）。
4. 見つけた欠陥は証拠バンドル付きで新規登録簿項目または issue
   として起票。Phase 6 の失敗は所見であり、省略する恥では
   ありません。

## 11. カバレッジマップ

| 登録簿項目 | テスト | 閉じる条件 |
|---|---|---|
| ED-02a 転送／NAT／トンネル／IPv6 | P6-03、P6-04、P6-05、P6-12 | 全脚合格 |
| ED-02b トラフィック下 multilink | P6-08、P6-09 | カウンタ、フェイルオーバ、品質脚が合格 |
| ED-02c DPDK PMD バインド | P6-02 | バインドが再起動を生き延びる |
| ED-02d / ED-14 FRR ライブ | P6-11 | 適用＋読み戻し＋隣接／セッションがライブ |
| ED-02e `FRR_NAME_PREFIX` | P6-11 手順3 | ライブデーモンで名前確認 |
| ED-02f / ED-04 zebra-rs 読み戻し | P6-15 | OSPF/BGP/ポリシーがライブ読み戻し |
| ED-02g / ED-05 zebra-rs apt | P6-14 | apt がピン版数を単独導入 |
| ED-02h Edge Ansible 通し | P6-01（再実行）、P6-21 | 現行ツリー収束＋teardown 記録 |
| ML-01 プラグイン実トラフィック | P6-08、P6-09 | 転送／カウンタ／フェイルオーバ／品質を観測 |
| ML-04 単一 Mutex | P6-10 | 測定表を記録。条件次第で閉じる／残す |
| AG-09 トレース | P6-16 | **本実行単独では閉じない**——手順採取済み、verb 実装＋再テスト必要 |
| AG-09 zebra-rs BGP | P6-15 手順3 | **本実行単独では閉じない**——表面採取済み、実装必要 |
| OP-03 aikonlee Ansible | P6-20 手順2 | setup-26.04＋teardown がライブ |
| OP-04 Edge teardown | P6-21 | teardown ライブ記録 |
| OP-09 ライブアップグレード | P6-19 | アップグレード＋ロールバック訓練がライブ（ホスト OS 半分は開いたまま） |
| 管理 Ansible 実走（BE-05 付録残件） | P6-20 手順1 | setup ライブ＋assert 証明 |

設計として Phase 6 の対象外：BE-01（実 Turnstile キー必要）、
ED-08（cradle multilink 操舵——表面が存在しない）、ED-09（SRv6
変換範囲——要件必要）、ED-18（提案）、FE-01/AG-11/ML-06/OP-01/
OP-05/OP-07/OP-08（判断、トリガー、または本ラボに無いハードウェア）。
cradle プレーン自体は P6-12 の枠でスモーク実行でき
（`edge_dataplane: cradle`、zebra-rs 必須）、初回ライブ挙動を記録
できますが、ED-02 のプレーン範囲を縮小する以上に登録簿項目は
閉じません。実行したら追加行として記録してください。
