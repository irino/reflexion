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
できるよう、各テストに「合格させられる登録簿サブ項目」
「必須変種毎の合否基準」「採取する証拠」を明記します。

現時点の状態：**準備済み・未実行。** 本書の記述は主張ではなく、
第9節の結果テンプレートは実行するまで空です。

第12節は本ランブックの単一 VM 版です。既存のエッジ VM しか
使えない場合、他のマシンはその中の network namespace になり、
DPDK 経路（と性能数値）以外はそこで実行できます。

全体を貫く正直さの規律は3つです。

- 設計どおり実行できないテスト（対向不在、未実装 verb、存在しない
  道具）は理由付きで **blocked** と記録し、黙って飛ばしたり部分証拠で
  合格にしたりしない。
- 実装がまだ存在しない箇所では、手順はその旨を明言し、将来の実装が
  必要とする表面の採取に留める（P6-15、P6-16 が該当）。
- **必須変種の部分集合では、どの項目も閉じない**（パッチ83、
  2026-12-13 本人指示）。複数のデータプレーン変種（kernel、
  VPP+AF-XDP、VPP+DPDK、cradle）、制御プレーン形態（FRR、
  zebra-rs）、その他の形態で合格が必要な場合、テストと登録簿
  項目は必須変種毎に文字付きサブ項目を持ち、各自が合格状態を
  持ちます。親は必須サブ項目全件合格でのみ閉じます。特に、
  カーネル経路の合格は DPDK/VPP 経路も要する項目を決して閉じず、
  VPP+AF-XDP の合格（単一 VM 版の veth 上を含む）は VPP+DPDK の
  要件を決して閉じません。真に該当しない変種は理由付き N/A と
  サブ項目一覧に明記し、黙って落としません。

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
  zebra-rs `26.12.4`、cradle-rs `1.1.10`、strongSwan/Docker/ntopng は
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
**露出したデバイストークン。** 上記規律にもかかわらず
デバイストークンがツール出力、ログ、証拠バンドルに現れた
場合は、漏洩として扱い次トランシェ前にローテーションして
ください（ユーザーガイド 5.6節）：デバイス接続中に
`POST /api/devices/{id}/rotate-token` すると新しいトークンが
チャネル経由で配送され、agent がそれで再接続した時点で
旧トークンは拒否されます。実行記録にはローテーション id と
完了を記録し、どちらのトークン値も記録しません。
ローテーションが pending の間は設計上旧トークンが使用可能な
ままなので、オフラインのデバイスの露出トークンは次回接続時に
初めて退役します。その窓が許容できない場合はデバイスの
承認を取り消してください。

カウンタ証拠は常に**ペア**です。採取→トラフィック→再採取。
単一スナップショットは増減について何も証明しません。

結果は第9節テンプレートに**サブ項目毎1行**（テスト毎1行では
ありません）で記録し、そこから登録簿と互換マトリクスへ反映
します（第10節）。生バンドルは実行記録と共に保管し、本
リポジトリにはコミットしません。

**クローズ規律（パッチ83）。** 以下の各テストは**サブ項目**——
必須変種と、それが合格させる登録簿サブ項目の対応——を列挙
します。手順は通常1変種（そのブロックのプレーン）について
書かれていますが、脚に別段の記載が無い限り、同じ手順と合格
基準を必須サブ項目全件について、プレーン選択を変えサブ項目毎に
証拠バンドルを採取して繰り返します。テストの話題脚は各変種内で
全件必須です。実行した脚だけで変種は合格しません。記録規則：

- サブ項目の結果は pass / fail / blocked / N/A（理由付き）です。
  「部分合格」は結果ではありません。合格した脚は測定値欄に
  記録し、サブ項目は開いたまま、欠けた脚を名指しします。
- 登録簿への効果欄はサブ項目を名指しします（「ED-02a.1 合格。
  ED-02 は a.2〜a.5 で開いたまま」）。親単独の「クローズ」は、
  その親の必須サブ項目全件が合格し真に閉じる場合のみです。
- 媒体は結果の一部です。単一 VM netns 版で合格したサブ項目は
  その旨記録し、一媒体／接続方式の合格を他（kernel ≠ AF-XDP ≠
  DPDK ≠ cradle、netns 対向 ≠ 管理された第2エッジ、VM NIC ≠
  物理 NIC）の合格として転記しません。
- 代替が例外になるのは登録簿がそう明記した場合のみ（ED-18、
  OP-01）で、一方の完了＋他方の置換済み／N/A 決定記録が必要です。

## 4. 準備

### P6-01 — ラボ構築とベースライン

- **項目：** 直接は無し。全テストの前提。ED-02h（実 26.04 VM での
  Edge Ansible 通し。初回は 2026-12-05）を部分的に果たします。
- **サブ項目（パッチ83）：** **P6-01a** FRR+VPP+DPDK 構築（ED-02h.1）、**P6-01b** kernel 収束（ED-02h.2、第6節切替時）、**P6-01c** VPP+AF-XDP 収束（ED-02h.3）、**P6-01d** zebra-rs+cradle 収束（ED-02h.4、第7節切替時）。各々その選択での playbook 収束＋冪等性＋agent 適用必須。一選択の収束はそのサブ項目のみ合格させます。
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
- **サブ項目（パッチ83）：** **P6-02a** VM（virtio）NIC の DPDK バインド（ED-02c.1）、**P6-02b** 物理 NIC のバインド（ED-02c.2／OP-08b、ベアメタル実機で本ラボの VM トポロジ外）。P6-02a 合格は P6-02b を合格させません。従来の「実/VM NIC」ではどちらでも ED-02c を閉じられました。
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
- **サブ項目（パッチ83）：** **P6-03a** VPP+DPDK、**P6-03b** VPP+AF-XDP（繰り返し）、**P6-03c** kernel（P6-12 脚2）、**P6-03d** cradle（zebra-rs+cradle で繰り返し。NAT/firewall は開示付きカーネルハイブリッド形式）。P6-04〜P6-07、P6-12、P6-13 と合わせて ED-02a.1〜a.4 をそれぞれ合格させます。単一プレーンの合格で ED-02a は閉じません。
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
- **サブ項目（パッチ83）：** **P6-04a** VPP+DPDK、**P6-04b** VPP+AF-XDP、**P6-04c** kernel（P6-12 脚5。パッチ83以前はこの脚が無く kernel IPv6 転送にテストが無かった）、**P6-04d** cradle。IPv6 転送は全プレーンで合格必須です。
- **手順：** P6-03 脚1を IPv6 で繰り返す
  （`fd00:50::10` → `fd00:60::10`）。ping6、iperf3 `-6`。
  前後で両エッジの `vppctl show ip6 fib`。
- **合格：** IPv6 トラフィックが端到端で転送され、FIB が設定
  アドレスと一致し、v6 失敗を v4 フォールバックが隠していない
  （採取物が線上の v6 を証明する）。
- **証拠：** iperf3 JSON、ping6 ログ、FIB 採取、tcpdump 抜粋。

### P6-05 — トンネルトラフィック

- **項目：** ED-02a（トンネル半分）。
- **サブ項目（パッチ83）：** **P6-05a** VPP+DPDK トンネル、**P6-05b** VPP+AF-XDP、**P6-05c** kernel VXLAN（P6-12 脚1）、**P6-05d** kernel GRE+xfrm（P6-12 脚1。従来「設定されていれば」で飛ばせたが両形式必須）、**P6-05e** cradle ハイブリッド、**P6-05f** 両端管理トンネル（登録済み2エッジ、ED-02a.5）。トンネル内 IPv6 の可否はサブ項目毎に記録し、運べない形式はそのサブ項目の制限として記録します（黙った欠落にしません）。
- **手順：**
  1. 管理ワークフローで WAN-A 上に `edge1`↔`edge2` トンネルを
     設定（現行設定モデルが既定とするトンネル種別。どれかを
     記録）。`lan1`↔`lan2` をそこへ向ける。
  2. iperf3＋ping 双方向 v4。次に v6。トンネル形式が v6 を運べない
     場合は、そのサブ項目の制限として記録します（脚を黙って
     落としません）。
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
- **サブ項目（パッチ83）：** **P6-06a** VPP+DPDK プラグイン、**P6-06b** VPP+AF-XDP プラグイン、**P6-06c** kernel nftables 1:1（P6-12 脚5。従来未検証で P6-12 の NAT 脚はマスカレードのみだった）、**P6-06d** cradle nftables ハイブリッド 1:1。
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
- **サブ項目（パッチ83）：** **P6-07a** VPP+DPDK 適用済み部分集合、**P6-07b** VPP+AF-XDP 同様、**P6-07c** kernel tc HTB（P6-12 脚3）、**P6-07d** cradle tc HTB。VPP outbound 階層スケジューリングは a/b では開示・未適用のままで合格可能な脚ではなく、a/b 合格を送出スケジューリング検証済みと記録してはいけません。ハイブリッド `vpp-dpdk-afpacket-wan` プレーンの送出スケジューリングは P6-22c（ED-18a.3）であり、P6-07 変種ではありません（判断 D7）。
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
- **サブ項目（パッチ83）：** **P6-08a** VPP+DPDK プラグイン転送／カウンタ（P6-09a と合わせて ML-01b／ED-02b.3 の話題一式）、**P6-08b** VPP+AF-XDP（ML-01a／ED-02b.2）、**P6-08c** kernel 操舵（P6-12 脚4、ED-02b.1。負荷分散は ECMP 形式でその旨記録）、**P6-08d** cradle操舵形式（ED-08実装済み、パッチ98、zebra-rs静的経路注入。ED-02b.4、必須実機脚・第35弾）、**P6-08e** 両端管理の方向独立性（脚4を登録済み2エッジで、ML-01c／ED-02a.5）。負荷分散脚（5）は a、b、c 各形式内で必須です。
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
- **第20弾結果（2026-12-22）：** P6-08b は FAIL（発見事項
  F52）。ポリシー投入は成立し matched/applied カウンタと
  label hits は priority/swap 順に動きましたが、操舵交通は
  どちらの WAN からも出ずブラックホール（ping 双方向100%
  loss、iperf 接続不可、対向捕捉なし）。ポリシー無しの素
  DIA は正常（wanNatEnabled=false 逆向き到達含む）で、撤回
  で交通が復旧しました。ED-02b.2／ML-01a は不合格。F52 は
  パッチ167でコード修正済み。第21弾で P6-08b（と P6-09b）を
  再実行すること——カウンタ増加だけでは合格ではなく、
  対向での egress 捕捉が必要です。
- **第21弾結果（2026-12-22）：** multilink AF-XDP 中核
  再検証は PASS（F52 脚条件：neighbor 未解決からの
  ml-on で再 apply なし、ping 双方向、priority/swap の
  label hits と対向捕捉 egress は選択 WAN 4/4・他方0、
  iperf 約315/364 Mbit/s、adjacency 解決かつ ip4-arp
  「ARP requests resolved」シグネチャなし、ml-off 撤回と
  DIA 復旧）。F54 参照中 label 削除拒否も併せて PASS
  （DELETE 400 名指し、文書残存、apply・交通維持、
  順序付き撤去クリーン）。これは中核脚条件の合格のみで、
  ED-02b.2／ML-01a 閉鎖は主張しません——P6-09b carrier
  timed 脚、品質再選択、IPv6、override、load-balancing、
  kernel 脚が残ります。
- **第23弾結果（2026-12-23）：** P6-08b の
  load-balancing 脚は PASS（load-balancing グループ、
  `iperf3 -P 8` 約94 Mbit/s で100Mbps basis 内、両
  label に hits——WAN-A 約+140k、WAN-B 約+22k——で
  両 WAN が交通を担いました）。kernel 形式 P6-08c は
  新規発見事項 F58／F59 で FAIL：初回 kernel
  multilink apply が未存在 steering table で HTTP
  502（`ip route show table 200`：`Error: ipv4: FIB
  table does not exist.`、configVersion 不変）、
  kernel load-balancing も ECMP argv（`table` が
  nexthop 節の後）で502でした。table 200 を手で
  事前作成すれば priority・swap とも正しく操舵
  しました（ping 各5/5）。両方ともパッチ179で
  コード修正済み、実機再検証待ちです。ED-02b.1 は
  閉じていません。

- **第24弾結果（2026-12-24）：** kernel P6-08c は
  PASS（priority／swap と load-balancing ECMP が
  実効。留保：IPv4 table 200 は事前に空で存在した
  ため F58 の未存在条件は v4 では未再現で、IPv6
  table は未存在で初回 apply が200でした）。IPv6
  steering は kernel PASS（gateway6 両WAN、
  priority／swap、ping6／iperf6 双方向、撤回
  クリーン）／AF-XDP FAIL（新規 F60：gateway6
  保存時の全 apply が HTTP 502、導出 `::/0` が
  ホスト RA 既定経路に負けて VPP FIB に載らない）
  でした。ED-02b.2／ML-01a と ED-02b.1 は閉じて
  いません。
- **第25弾結果（2026-12-25）：** WAN デフォルト
  経路候補を判定どおり、格上げなしで実施しました。
  AF-XDP 静的候補中核は PASS（metric 順序／swap、
  同 metric ECMP、link-local gateway6、ホスト main
  既定経路不変、F60 の502解消）。carrier／monitor／
  再起動／撤回は新規 F61 で PARTIAL（carrier 除外
  と monitor ウォーターマークが実効せず。パッチ191
  でコード修正済み——runtime 再収束経路新設、carrier
  は物理 netdev 解決）。kernel は F62 で PARTIAL
  （table 199 未存在読みで初回 apply が502。補足では
  事前作成後に交通成立。パッチ192でコード修正済み
  ——未存在を空扱い、分類器一元化）。cradle は F63
  で FAIL（ピン留め zebra-rs 26.12.1 が apt から消え、
  26.12.4 では読み戻し502。機構訂正：版差ではなく
  読み戻しコマンド形式の誤り、vtysh brace 形式対
  native yaml 形式、両版実物プローブで一致確認。
  パッチ193でコード修正済み——native YAML 読み戻し、
  error reply 拒否検査、bgp redistribute
  kernel→connected、ピン 26.12.4＋直接 deb
  フォールバック＋hold）。運用者／Tunnel／学習は
  F64 候補で PARTIAL（学習 overlay 空。ラボ注入
  失敗——RA 衝突・DHCP onlink 不足——＋F61 に隠れた
  未検証。製品修正なし。Tunnel 非再帰は未実施）。
  プレーン切替は PARTIAL。ED-02b.1／b.2・ML-01a は
  閉じず、未決親21件不変です。
- **第26弾予定（F61〜F64 再検証、未実施）：**
  (a) F61 carrier／monitor 実効（AF-XDP・kernel）：
  carrier down 除外と failback を計時 ping で、
  monitor ウォーターマーク降格と復旧を確認し、
  monitor 窓*中*に状態ファイルと両 netdev の sysfs
  carrier を `cat` で採取します（窓の後だけでは
  不可）。(b) F62 未存在 table 199 状態からの kernel
  初回 apply：flush では table は消えないため、
  再起動か明示消去で未存在状態を作ってから apply
  し、table 199・入口 rule・交通を確認します。
  (c) cradle 候補一式：metric 順序／swap、同 metric
  ECMP、link-local gateway6、carrier 除外、運用者
  metric 0 対 WAN metric 300、撤回残留、zebra 文書
  と native YAML 読み戻し。(d) 学習候補（F64 再現
  形状）：RA は metric 変更か gateway fe80::3 で
  ホスト RA 既定経路と衝突しない形にし、注入
  デフォルトが無ければ脚の準備自体を名指しで失敗
  させる注入 assert を置き、DHCP 経路には onlink
  を付けます。キャプチャ一覧：注入前後の default
  表示（終了コード含む）、`ip -json` main table
  両 family、runtime overlay、plan 候補、FIB／
  table 199、journal、monitor 窓中の状態ファイル
  と両 netdev の sysfs carrier。(e) Tunnel
  デフォルト非再帰：endpoint ホスト経路の存在、
  トンネルデフォルトの実効、再帰形状の名指し失敗。
  全期間ホスト main 既定経路不変。DPDK 形式は別
  です。

- **第26弾結果（2026-12-25）：**判定どおり、
  格上げなし。PASS：F62 kernel 未存在 table 199
  初回 apply、F61 kernel carrier／monitor、F61
  AF-XDP monitor watermark、cradle 描画・native
  YAML 読み戻し（F63）、RA 学習候補、Tunnel
  デフォルト非再帰と再帰形状の名指し失敗。FAIL：
  AF-XDP carrier 除外（F65、interface-map 橋渡し
  候補が tap へフォールバック）、cradle 交通
  （F66、候補が管理デフォルトに admin distance
  で敗北）、DHCP 学習候補（F67、取り込み・FIB
  勝利も adjacency 未解決）。プレーン切替は
  PARTIAL（残留 XDP が cradle attach を阻害）。
  F65〜F67 はパッチ195〜197でコード修正済み
  （F66 は `fwd` 転送 VRF。cradle FIB 直接投入は
  所有権・preference・replay 契約が無くプローブ
  で不採用）、実機再検証は第27弾待ちです。
  ED-02b.1／b.2・ML-01a は閉じず、閉じた親は
  なく未決親21件不変です。
- **第27弾結果（2026-12-25）：**判定どおり、
  格上げなし。PASS：F65 interface-map 形状での
  AF-XDP carrier 除外（欠落1発、約0.41秒、down
  窓で overlay false、failback）、F67 実リース
  形状での DHCP 学習候補（被覆なし形状の名指し
  保留、dhcp＋gateway6）、プレーン切替残留
  （手動 XDP detach なし）。PARTIAL：F66 `fwd`
  VRF での cradle 交通——IPv4 全形状 PASS
  （iperf 約489 Mbit/s、管理デフォルト不変、
  撤回クリーン）だが IPv6 は全形状0/5（新規
  F68：cradle eBPF datapath に ND／multicast
  punt が無く、転送 FIB に `::/0` があると
  solicited-node multicast 宛 NS が WAN
  nexthop へ転送され冷状態 IPv6 が開始できない。
  VRF 特有ではなく cradle 一般。ピン留め
  zebra-rs 26.12.4／cradle-rs 1.1.10 に設定
  knob なし）。直接 deb フォールバックは未実施
  （apt ピン経路のみ）。パッチ199で tc flower
  punt フィルタ（ff00::/8、224.0.0.0/4、
  broadcast）を cradle プログラムの前段に描画
  しますが、順序は実機未証明で、上流 datapath
  の punt が本筋です。ED-02b.1／b.2・ML-01a は
  閉じず、閉じた親はなく未決親21件不変です。
- **第28弾結果（2026-12-25）：**判定どおり、
  格上げなし。脚1 冷状態 ND 中核は FAIL
  （F68 継続。IPv4 PASS、管理デフォルト不変）。
  脚2 フィルタ順序・WAN 放出は FAIL（flower
  フィルタは全 cradle ポートに描画済みだが、
  冷状態 NS 12発で pref1 カウンタが増えず、
  NS の WAN 放出も NA もありませんでした——
  TC ingress flower は NS に当たっていません）。
  脚3 非 VRF 対照・同型面と脚4 bridge SVI・
  再起動／プレーン切替後の冷状態再開・撤回
  残留は停止条件で未実施、直接 deb
  フォールバックも未実施です。新規 F69：
  2回目以降の apply が全て tc teardown の
  ingress／clsact 名前不一致（`Invalid qdisc
  name: must match existing qdisc`）で502に
  なり、撤回・復旧 apply も同エラーで撤回
  apply は未成立、cleanup に留保が残りました。
  パッチ201でコード修正済み（teardown は
  root・ingress・clsact を試行）、実機再検証
  待ちです。F68 の順序切り分け：cradle TC は
  clsact filter ではなく tcx link attach
  （aya 0.14 が kernel >= 6.6 で tcx を自動
  選択）で、tcx ingress は clsact filter より
  前に走り、XDP は NS を PASS し tcx
  `l3_forward_v6` が消費するため、flower
  pref1 は順序上後ろで到達しません——一致
  条件の問題ではありません。確定度は高いが
  未確定で、bpftool 実測は未取得です。自前
  tcx prepend が本命の回避策ですが eBPF
  埋め込みと link ライフサイクルが要り
  ローカル未証明のため今回実装せず、FIB
  `ff02::/16` LOCAL は契約未証明、AF_PACKET
  ND 応答は次善、nft／bridge／proxy ND／
  flower 条件変更は不成立で、上流 datapath
  の punt が本筋です。ED-02b.1／b.2・ML-01a
  は閉じず、閉じた親はなく未決親21件不変です。
- **第29弾結果（2026-12-26、全脚）：**
  脚1順序確定PASS（`bpftool net show` で全cradle
  ポートに `tcx/ingress cradle_tc` / `tcx/egress
  cradle_egress` link attachを実測、kernel
  7.0.0-48-generic、tcxがclsact flowerより前に
  走ることを確定）、脚2 PARTIAL（再apply7回・
  撤回全て200でF69再apply詰まり解消、復旧は
  新規F70で502）、脚3冷状態ND FAIL（F68継続、
  ping6 0/5、pref1カウンタ0）、脚4 FAIL・未証明
  （F70で形状成立せず）、直接deb未実施、br1
  （DOWN）残留、VM cleanup完了configVersion 985。
  F70は撤回後空フックの `Error: Invalid handle.`
  不在形で、パッチ203でコード修正済み（両フック
  deleteを試行し、正確な形状を `tc qdisc show`
  読み戻しでフック空を証明した場合のみ受理）、
  パッチ204で空cradle形状はfwd VRFを描画しない。
  ED-02b.1/b.2・ML-01a未閉鎖、未決親21件不変。
- **第30弾結果（2026-12-26、全脚）：**
  配備scp承認タイムアウトで一度停止後再開し、
  判定どおり格上げなしで記録します。脚1 F70
  PARTIAL（Invalid handle解消・復旧apply2周
  全て200も撤回cand-offが新規F71で4回502）、
  kernel QoS同型面PASS（全apply200）、脚2 A
  tcx prepend PARTIAL中核成立（順序・冷状態ND・
  WAN放出なし・unicast退行なし実測。pin adopt
  不成立・SVI不成立で厳密条件未達、B切替不要）、
  脚3冷状態ND・同型面PARTIAL（全形状5/5、
  同型面成立、撤回502 F71、MLD未証明）、直接deb
  未実施、VM cleanup完了configVersion 1031・
  br1残留解消。F71（宣言とネスト参照の混同。
  trim一致検証、routing_yaml無条件参照）は
  パッチ206でコード修正済み（共有述語が宣言と
  参照の両半分を駆動、宣言組ゲート、merge／
  readback同型面にも適用）。F72（zebra再起動で
  文書・VRF・tcx揮発、再収束経路なし）は
  パッチ207でzebra watchdogを追加しengine経由
  full syncで復旧（単一適用者維持）。留保：
  再起動後running-config空は未実測で第31弾
  捕捉で確定します。F73（bridge addr6が
  add-switch境界を渡らない）はパッチ208で
  syncgen→add-switch→cradle／VPP SVI描画まで
  運びます。kernel bridge未描画はparity残件
  として名指しnoteに残します。A本実装前提：
  predicate拡張（multicastのみではNA unicastが
  消費され、link-local宛＋NS／NAで冷状態全通）、
  bpffs pin一律EPERM（原因未確定、fd保持＋
  再起動時再attach要）、VLANローカル宛unicast
  設計判断、agentのAGPL-3.0-or-later配置と
  整合させるeBPF license判断。ED-02b.1／b.2・
  ML-01a未閉鎖、閉じた親はなく未決親21件不変。
- **第31弾結果（2026-12-26、全脚）：**
  判定どおり格上げなしで記録します。脚1 F71
  PASS（cand-off 3回とも200、空形状でfwd VRF
  残留なし、routing単独OSPFで宣言＋ネスト参照
  描画・apply200、再apply200）、脚2 F72 PASS
  （zebra-rs再起動が手動applyなしで復旧、
  再起動後running-config空{}を実測確定、agent
  再起動tick経路も復旧、空形状でループなし）、
  脚3 F73 PARTIAL（br1 addr6描画・冷状態ND NA
  成立・撤回／再apply200も、SVI echo・bridge
  交通は全て0/5で新規F74）、脚4 A前提PARTIAL
  （predicate対照再確認——punt4はgateway宛
  ping6 5/5もclient2宛・逆向き0/5、punt5は
  全て5/5。bpffs prog pin成功で第30弾の一律
  EPERM再現せず原因未確定・fd保持前提不変、
  MLD未証明、VLANローカル宛unicast未実測）。
  直接deb未実施、VM cleanup完了configVersion
  1070。F74の機構はmember ingress L2段でSVI宛
  unicast／ARPがlocal delivery前に消費される
  ことを証拠で確定しました。その後パッチ
  210〜212でSVIアドレスdoc描画とA tcx punt
  部品・配線をコード実装済み、実機未証明です。
  ED-02b.1／b.2・ML-01a・ED-02a.4／b.4閉鎖
  主張なし、閉じた親はなく未決親21件不変。
- **第32弾結果（2026-12-26、全脚）：**
  判定どおり格上げなしで記録します。脚1 F74
  PARTIAL（SVI echo IPv4／IPv6とも2周5/5でSVI部
  解消も、bridge transit client1⇔client2双方向・
  iperfは全て0/5、LANフレームがWAN経由L3転送で
  なく別bridgeメンバーへL2 flooding、LAN ARP／NS
  も同メンバーへ漏れ）、脚2 A冷状態ND PASS
  （gateway／client2／逆向きping6・IPv4双方向・
  WAN gateway全て5/5、WAN-B放出なし、iperf IPv4
  約373／IPv6約395 Mbit/s sender SUM・単一VM
  veth、F68冷状態ND解消確認。F68脚のみ）、脚3
  同型面PARTIAL（ARP・ff02::1／::2応答、
  broadcast／DHCP／multicastのWAN放出なし、plain
  DIA全5/5、kernel QoS HTB・撤回後再apply・全5/5、
  RSはLAN捕捉まででRA応答未証明。broadcast ping・
  224.0.0.1応答なしは応答者不在で判定材料外）、
  脚4 MLD未証明（join／query窓でreport捕捉できず、
  脚5捕捉で遅延MLDv2 report 1件観測も製品欠陥と
  判定しない）、脚5 VLAN FAIL制限F75（tagged
  ARP／NSはpunt成立・応答も、taggedローカル宛
  unicast echoはpuntされずWAN-Aへ転送され0/5）、
  脚6再起動順序PASS（zebra-rs／agent両順序とも
  手動applyなし復旧、iperf約456／426 Mbit/s）、
  脚7撤回残留PASS（VRF・br1・punt／cradle tc・
  bpffs残留なし）。直接deb未実施、VM cleanup完了
  configVersion 1106。その後パッチ214でF74
  transit修正をコード実装済みです（SVI MAC宛punt、
  local_macs map、SVI MACのみruntime収集、routed
  MAC除外、VRRP仮想MAC transit未対応）、実機
  未証明。F75は制限明記のみで修正未着手です。
  ED-02b.1／b.2・ML-01a・ED-02a.4／b.4閉鎖主張
  なし、閉じた親はなく未決親21件不変。
- **第33弾結果（2026-12-26、全脚）：**
  判定どおり格上げなしで記録します。脚1 F74
  PARTIAL（transit中核は実機成立：SVI echo・
  client1⇔client2 transit IPv4／IPv6双方向全て
  5/5、撤回・再apply後も全5/5、iperf約338／
  296 Mbit/s sender SUM、WAN-A経由L3転送で
  TTL／hlim減衰、transit unicastのwan-b漏れ
  なし。ただしLAN ARP request 1件・NS 1件が
  もう一方のbridgeメンバーへfloodし「LAN
  ARP／NS漏れなし」条件未達。パッチ214
  datapath実効はtransit中核について証明済み）、
  脚2 MLD PARTIAL／未証明（広窓でもkernel生成
  report捕捉なし、crafted reportは補充のみ）、
  脚3 RA PARTIAL／未証明（RA daemon不在、RSは
  LAN捕捉・RA応答なし・WAN放出なし）、脚4
  直接deb未実施（apt候補がピンと一致し
  フォールバック経路を通っていない、合格に
  含めない）、脚5 F75 VLAN制限記録のみ
  （再検証脚なし）。VM cleanup完了
  configVersion 1129。機構調査（読み取り専用）：
  漏れコピーはpunt後kernel bridge floodingと
  判定（確定に近い。cradle XDPはplain bridge
  BUMをfloodせずピン留め逆アセンブルで確定、
  TC l2_switchへはpuntのTCX_PASSがtcx chainを
  終了させるため到達しない。ホスト発BUM非漏れ
  1件は反証候補として未説明）。BUMを全
  メンバーへfloodするのはVPP bridge domain・
  cradle L2_MEMBERS・kernel bridge三面共通の
  switch意味論であり、漏れなし条件はswitch
  意味論では原理的に満たせません。メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）。datapath変更は行っておらず、F74は
  閉じました。ED-02b.1／b.2・ML-01a・
  ED-02a.4／b.4閉鎖主張なし、閉じた親はなく
  未決親21件不変。
- **第34弾結果（2026-12-26、全脚実行、判定どおり
  格上げなし）：** 脚1メンバー間L2 PASS（冷状態
  ARP／NS双方向・応答は要求元へのunicastのみ、
  IPv4／IPv6 unicast双方向5/5をL2で、broadcast／
  multicastメンバー間到達・routed WAN放出なし、
  FDB／cradle L2学習は正しいメンバーport、既知
  unicastの不要floodなし、SVI／transit退行なし・
  iperf sender SUM約349／389 Mbit/s、撤回残留なし・
  再applyで交通復旧。unknown unicastはメンバー
  のみへfloodしswitch意味論として記録）、脚2機構
  直接証明PASS（flood系flag on・isolated off、
  BUM注入前後でcradle ebpf statsとpunt／cradle_tc
  run_cnt不変のためflood主体はpunt後kernel
  bridgeと数値で証明。ホスト発・crafted BUM
  （DHCP、MLDv2 report、RA、IPv4 multicast、
  tagged ARP／NS）は全て他メンバーへ到達し
  routed WAN放出なし、第33弾の非漏れは再現せず）、
  脚3 MLD／RA PARTIAL／未証明（join／query／遅延窓で
  kernel生成MLD report捕捉なし、RA daemon不在で
  RA応答なし。crafted／RSは補充のみ）、脚4直接deb
  未実施（apt候補が両ピンと一致しフォールバック
  経路を通っておらず、合格に含めない）、脚5 F75
  制限記録のみ、新規欠陥なし、VM cleanup完了・
  configVersion 1171。閉鎖監査（パッチ218）：
  **F74は閉じました**（第32弾SVI・第33弾transit
  中核・第34弾メンバー間L2＋機構証明）。MLD／RA
  未証明とF75は分離した残件です。ED-02b.1は
  閉じません（修正後kernel品質再選択の正式合格
  なし、IPv4未存在table条件未再現）、
  ED-02b.2／ML-01aは閉じません（gateway6後
  AF-XDP IPv6 multilink合格なし、tunnel-loopback／
  enforcement脚なし）、ED-02g／ED-05とED-02h.4は
  正式合格にしません（fresh apt導入・upgrade
  dry-run・changed=0の2回目実行が記録にない）、
  ED-02a.4／b.4は第35弾向けに開いたままです。
  閉じる親なし、未決親21件不変。
- **第35弾実施済み（2026-12-27、cradle完成脚）：**第35弾（2026-12-27、cradle完成脚）は全脚実施しました：A2 IPv6 PASS、B1 multilink中核 PASS、B2 quality PASS、B3 carrier PASS、B5 ECMP PASS。A1 NAT／firewall FAIL（F76）、A4 LAN-NAT FAIL（F76）、A3 tunnel FAIL（F77）、A7 IKEv2 FAIL（F78）、A5 QoS FAIL（F79：HTB上限は実効、DSCPマーキングと逆向きpolicer区別なし）、A6 PARTIAL、B4 IPv6 multilink PARTIAL（priority脚はラボpeerアドレス喪失で未証明）、B6 tunnel egress blocked（前提A3 FAIL）、B7 PARTIAL／BGPはFAIL（F80：zebra-rs文書拒否）、B8 blocked。開示noteは全applyで不在でした（F81）。VM cleanup完了、configVersion 1270。閉鎖主張なし（ED-02a.4／b.4、ED-08、ED-02f.4、ED-04d、AG-09bはいずれも全脚合格ではありません）、未決親21件不変。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。
  以下は実施前に固定した計画の記録です。
- **第35弾計画（実施前固定）：**
  単一VMのcradle残件を1弾で扱います。MLD／RAと
  直接debフォールバックは判断待ちで、同乗するか
  未定です。合格条件を事前に決める判断がない
  限り本弾の合格条件にはせず、未実施脚を合格に
  含めません。閉鎖監査のED-02b.1 kernel品質と
  ED-02b.2／ML-01a AF-XDP IPv6／tunnel-loopback
  残件は別プレーンのため本弾の中核には入れず、
  後弾か決定済み同乗で扱います。
  0. **前提確認（閉鎖監査残件）：** 正式P6-14 apt脚
     （fresh／pre-zebra形状でaptがピンzebra-rs
     26.12.4とcradle-rs 1.1.10を自力導入、
     `apt-cache policy`取得、ピンが
     `apt-get upgrade --dry-run`を生き残ること、
     apt経路か直接deb経路かを記録。ED-02g.1／g.2・
     ED-05a／b）と、P6-01d冪等性（Ansible cradle
     収束＋2回目changed=0＋agent apply。
     ED-02h.4）。第34弾までの支持証拠では代替
     しません。
  1. **ED-02a.4話題一式残り**（P6-03d、P6-04d、
     P6-05e、P6-06d、P6-07d、P6-12g、P6-13c）：
     cradle hybrid形式を実交通で——NAT／firewall、
     IPv6、トンネル、LAN-NAT 1:1、tc HTB QoS、
     cradle転送経路上のstrongSwan IKEv2——各々
     apply・双方向交通・カウンタ／捕捉・冪等
     再apply・撤回残留なし。第34弾までに証明済みの
     bridge／SVI／transit／冷状態ND／DIAはsanity
     確認であり話題一式として再主張しません。
  2. **ED-02b.4／ED-08 cradle multilink**
     （P6-08d、P6-09d）：zebra-rs静的経路注入操舵を
     実交通で——priority／swap egress対向捕捉、
     劣化下の品質再選択、carrier断timed failoverと
     failback、IPv6 steering、load-balancing ECMP
     形式の記録、トンネルリンク出口の問題（kernel
     トンネルデバイスはeBPF portではないためpuntか
     dropかを観測どおり記録）。話題脚は全件必須で、
     静的nexthop選択のみではED-08a／bは合格しません。
  3. **ED-02f.4／AG-09b同乗**（P6-15d／e）：
     zebra-rs＋cradle読み戻し一式（OSPF／BGP／
     prefix／policy、脱落knob注記）と、管理
     ワークフロー経由`get-bgp-status`がEstablished
     対向を返すこと、生vtyctl面の取得。
  合格条件は上記番号項目どおりです。実施していない
  脚を実施したとは書かず、片方Passで親を閉じず、
  結果は子項目（ED-02a.4、ED-02b.4、ED-08a／b、
  ED-02f.4、AG-09b、ED-02g.1／g.2、ED-05a／b、
  ED-02h.4）の範囲でのみ記録します。
- **第36弾実施済み（2026-12-27、fail-closedガード・F81 note・橋渡しpuntプローブ）：**第36弾（2026-12-27、F76〜F78橋渡しpuntプローブ。プローブ弾であり、手作業成立は方式証明までで製品合格ではありません）は全脚実施しました：脚0ガード・F81成立（masquerade単独は開示noteが実態一致でapply成功、firewall deny／LAN-NAT／tunnel／IKEv2はいずれもHTTP 502で形状名指し拒否、configVersion不変、部分適用なし、DIA維持）。F76は部分成立で橋渡し中核が成立しました（routed port宛IPv4をcradle_tcより前の手作業tcx puntでkernelへ渡すとmasqueradeとLAN-NATが双方向成立し、fragment／ICMP error、priority／swap steering、bridge回帰も成立、関係捕捉に平文・未変換egressなし）が、firewall denyは製品描画形では不成立でした：fwd VRF配下ではnftables forward hookのINが物理ingress名でなくfwdになるため、iifname描画の是正が必須です（F76副機構、新規番号なし）。load-balancingは分散しませんでした（kernel tableの単一nexthop、egressはWAN-B単独。未成立として開示）。punt併用でDSCPマーキングはワイヤに出ましたが（EF）逆向きpolicer区別は依然なく（F79残件）、HTB上限は実効のままでした。遷移漏れ窓の定量は未実施です（開示）。F77は不成立でした：tunnel decapはXDP段（cradle_xdp）で消費されTC puntに届かず、enslavement／静的neigh／port化／GREの各形とも交通不成立でした。F78は部分成立でした：charonをfwd VRFで起動するとSAが確立し再起動後も再確立しましたが、内側交通は不成立（F77依存）でpeer-origin initiateも未成立でした。fail-closedは保持され平文egressはありませんでした。新規欠陥なし。VM cleanup完了、configVersion 1388、全インタフェース未割当、AF-XDP復帰、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していません。同時進行の本実装（別担当）ではF76 punt拡張A（routed port宛IPv4をreflexion_puntでkernelへpuntし、nftables forward／input／classifyのiifnameをfwd VRF下でも効く形へ是正）を製品コードへ入れますが、ガード解除は本実装＋再検証合格後で、本パッチ群では解除しません。tunnel／IKEv2ガードは維持します。F77／F78はDプローブ（routed portのeBPF無効化）か制限正式化かの次段判断として残し、ここでは決めません。
  事前に固定した計画は実施記録として以下に残します。
- **第37弾実施済み（2026-12-27、F76 punt再検証、F82）：**第37弾（2026-12-27、F76 punt再検証。ガード一時解除は検証ビルドのみで、製品ビルドのガードは維持）は全脚実施しました：脚0ガードPASS（deny outbound／inbound、port-forward、LAN-NAT、tunnel none、IKEv2 PSKはいずれもHTTP 502で形状名指し拒否、configVersion不変、DIA維持）。脚1 masquerade PASS。脚2 punt直接証明PASS（tcx順序reflexion_punt→cradle_tc、routed_macs、run_cnt増加）。脚3 QoS PASS（HTB上限実効、DSCP EFがワイヤ到達。逆向きpolicer区別が出現しましたが記録のみで、F79の格上げはしません）。脚4 steeringはラボ形状補充後にPASS（priority／swap）、load-balancingは単一egressのみで開示残件です。脚5 bridge PASS。脚6遷移・再起動PASS。脚7遷移漏れ窓は漏れありで合格主張なし（合計1,044件、10クラスタ、各約0.19〜0.24秒、全件未変換、定常時denyは実効、機構未確定）。脚8a deny PASS、8b LAN-NAT 1:1 PASS、8c inbound deny-all PASS、8d port-forward FAIL（新規F82）、8e deny＋LAN-NAT併用PASS。F82は、backend syncgenが`classification.destination.ipProtoPort`の中身を`destination`直下へ平坦化する一方、agentは`destination.ipProtoPort.interface`を読むため、保存形状のport-forward（および同型のnat1to1）が全プレーンで常にapply失敗する欠陥です。パッチ225で修正済み、実機再検証待ちで、合格主張はしません。VM cleanup完了、configVersion 1482、全インタフェース未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除しません（deny／LAN-NAT／tunnel／IKEv2維持）。遷移漏れ窓の機構切り分けとガード解除判断は次段です。
- **第38弾実施済み（2026-12-28、F82実機再検証、漏れ窓機構確定、F83）：**第38弾（2026-12-28、F82実機再検証、遷移漏れ窓の機構確定、F83）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；cradle（検証ビルド、deny/LAN-NATガードのみ解除）はport-forward PASS、nat1to1 PASSで未変換LAN送信元はワイヤに出ず、edgeAccessはPARTIAL；kernelはport-forward PASS、nat1to1 PASS、edgeAccess PARTIAL；AF-XDPは3形状とも交通成立だがPARTIAL。F82は3プレーンとも実機解消した。edgeAccessは指定外WANで全プレーン素通し（ACLは指定interfaceにのみ付き、他WANにinboundポリシーが無い）で、番号付けせず意味論観測として記録する。inbound deny-allを全WANへ広げるかは本人判断で、ここでは決めない。脚2遷移漏れ窓は機構がnft側と確定し、合格主張なし（1,276件、12クラスタ、各約0.185〜0.242秒、全件未変換。クラスタ中もpunt run_cntは全量継続し、nftサンプラがテーブル不在・不完全を捕捉——rebuild_nftのflush→delete→逐次再投入の窓。定常時deny実効）。パッチ227で修正済み（単一の原子的なnft -f -トランザクション）、実機再定量待ち。新規F83：AF-XDP inbound ACL撤回が毎回502 acl_del retval -142 ACL_IN_USE_INBOUND（plan順撤回が適用中のまま削除し、オブジェクトが未適用で残留）。パッチ228で修正済み（detach先行）、実機再検証待ち。VM cleanup完了、configVersion 1613、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していない（deny/LAN-NAT/tunnel/IKEv2維持）。ガード解除とedgeAccess他WAN意味論は、第39弾再検証後の次段判断である。
- **第40弾実施済み（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）：**第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
- **第41弾実施済み（2026-12-29、F87再検証、F88観測、回帰）：**第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。
- **第42弾実施済み（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）：**第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。
- **第43弾実施済み（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）：**第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。
- **第44弾実施済み（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）：**第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
- **第45弾相当実施済み（2027-01-01、新規KVMラボ、パッチ247、F91）：**第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
- **第46弾（2027-01-01、KVMラボ、パッチ248〜249）：**
  脚0 LAN-NAT単独PASS（F91解消を実機確認）、脚1
  LAN-NAT＋multilink FAIL（返信がWANへ再steering。
  multilinkポリシー単独でも再現しF91でもF88でも
  ない）、脚2 nat1to1回帰・重なりPARTIAL、脚3 QoS
  policing区別・EF PASS、脚4 cradleガードPASS
  （tunnel VXLAN／IKEv2名指し拒否。cradle IPv6
  static route 502は別観測）、脚5 cleanup・秘密
  スキャンPASS（最終configVersion 72）。脚1の機構は
  F92（multilink inventoryでWANがLANと分類され
  lan-rxポリシーがWAN ingressにもattach。kernelの
  無制限steering ruleも同型）で、パッチ250で両方を
  修正。KVMラボであり従来VM第45弾本体の代替では
  ない。閉じた親なし、未決親21件不変。
- **次（未実施）：**KVMラボで第47弾——パッチ250時点の
  F92再検証（multilinkポリシー単独priority／swap、
  LAN-NAT＋multilink、apply-on-wan-rx形状、kernel面
  multilink ingress制限、nat1to1／QoS回帰スポット、
  cleanup）。別途、従来VM復帰時は第45弾本体
  （prestate configVersion 2492、残留XDP観測）を
  独立した弾として実施し、KVM結果で代替しない。
  nat1重なり併用意味論とcradle IPv6 static route
  502は本人判断の残件として記録し、事前に切り分け
  ない限り合格条件に混ぜない。ガード解除と
  edgeAccess他WAN意味論、F88修正方向は本人判断の
  まま。第46弾だけで閉じる親は無い。
- **第36弾計画（実施前に固定したもの。fail-closedガード・F81 note・橋渡しpuntプローブ）：** (1) ガード脚——cradle applyでfirewall deny／LAN-NAT 1:1／port-forward／tunnel（none・psk）／IKEv2（PSK・証明書）形状が名指し拒否されること（masquerade同居含む）、masquerade単独は開示noteがapply応答に見えて適用されること、DIA・IPv6・multilink・bridge形状が適用できること、撤回→空→再applyが収束し、tunnel形状のままcradleからプレーン切替しても詰まらないこと。(2) F81脚——開示note（hybrid・ECMP・QoS・masquerade）が初回applyと冪等再applyの応答に原文で現れること。(3) 橋渡しpuntプローブ（設計メモ§4）——F76の手動punt-all-IPv4（masquerade・deny・LAN-NAT双方向、conntrack、egress干渉、steering併用、bridge回帰、遷移窓）とF77／F78のdecap段・enslavement・charon fwd化。共通合格条件：WAN捕捉に平文・未変換egressとdeny対象通過が1件も無いこと。プローブ不成立ならガードを外さず制限を正式化します。F79は開示受容枠で別判定、F80（BGP文書）は別修正。第36弾単独で親は閉じません。
### P6-09 — multilink フェイルオーバと品質再選択

- **項目：** ML-01（フェイルオーバ／品質）、ED-02b、ML-04
  （観測脚。P6-10 参照）。
- **サブ項目（パッチ83）：** **P6-09a** VPP+DPDK でフェイルオーバ／品質再選択／IPv6／ポリシー毎オーバーライド、**P6-09b** VPP+AF-XDP で同一一式、**P6-09c** kernel 操舵のフェイルオーバ**と品質再選択**（P6-12 脚6。従来 kernel はケーブル切断再操舵のみで品質再選択の脚が無かった）、**P6-09d** cradle failover／品質／IPv6形式（P6-08dと同じ、ED-02b.4、第35弾）。話題4脚は a 内でも b 内でも全件必須です。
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
     劣化 VM が無い場合、複数 VM トポロジではこの脚は合格ではなく **blocked** です（単一 VM 版・第12節は、対向 namespace の `tc netem` でこれを解除します）。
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
- **第20弾結果（2026-12-22）：** P6-09b のキャリア断脚は
  P6-08b と共に FAIL（F52）。WAN-A carrier down 中も label
  hits は断側 WAN に増え続け（+17）WAN-B へ移らず、
  failover は不成立で、F52 の交通ブラックホールも重なり
  ました。carrier-down failover は登録簿 F52 に記録した
  別途未実装の設計判断です（AF-XDP carrier は VPP
  ハードウェアリンク状態へ伝播しない）。パッチ167の F52
  修正は解決状態の変化を治すものでキャリア喪失は治さない
  ため、第21弾では failover 挙動を前提せず観測どおり記録
  すること。
- **第21弾結果（2026-12-22）：** carrier-down は観測のみ
  （合否脚ではない）：priority 成立中に WAN-A carrier
  down で ping 10/10 loss、label hits は断側 WAN に
  +17 増え続け移らず、carrier up で即復旧——当時の実装
  どおり failover 不成立。パッチ172〜173でホスト carrier
  feed を実装済み（2026-12-23本人決定 (a)）。第22弾で
  手順1を timed 脚として実行します（ping -D -i 0.2 で
  中断時間計測、failback 記録）。品質・IPv6・override
  脚は第21弾では未実施です。
- **第22弾結果（2026-12-23）：** P6-09b carrier timed
  脚 PASS。まず priority 成立（ping 双方向5/5、iperf
  約303/355 Mbit/s）。`ping -D -i 0.2`＋長尺 iperf3
  （45秒、333 Mbit/s sender）中の WAN-A carrier down で
  応答中断1.03秒（欠落4発）、label hits は WAN-B へ
  移動（0→11→56）し WAN-A で凍結、failover 中も逆向き
  ping 5/5、carrier up 約3秒で failback（WAN-A hits
  再開、WAN-B 凍結、ping 双方向5/5）。ホスト carrier
  feed（パッチ172〜173）を実機確認しました。合格は
  carrier 脚のみで、ED-02b.2／ML-01a 閉鎖は主張せず、
  品質再選択・IPv6・override・load-balancing と kernel
  脚が第23弾に残ります。
- **第23弾結果（2026-12-23）：** 品質再選択は PASS
  （link-quality グループ、WAN-A へ netem delay400
  ＝400ms＋5% loss：約15秒で WAN-B へ再選択——
  WAN-A hits 凍結、WAN-B hits 増加——解除後約30秒で
  WAN-A へ復帰。ping 双方向5/5、iperf 約272
  Mbit/s）。ポリシー毎 override も PASS（プラグイン
  CLI `fwabf quality-requirements policy 31 rtt 10`
  で /24 側ルールだけを絞り、mild impairment 下で
  絞った側は WAN-B +10／WAN-A +0、既定側は WAN-A
  +10／WAN-B +0。clear で消去確認）。IPv6 multilink
  は新規発見事項 F57 で FAIL：fd00:60::/64 の
  priority・swap とも apply 200 で ping6／iperf6 は
  通りましたが、policy6 matched 113,920／applied
  0／fallback 113,920、label6 hits 0 で素の routing
  のみ、steering は効いていません。原典に gateway6
  は無く、v6 next-hop の供給源は本人の設計判断
  です。パッチ178は steering できないルールを
  名指しするだけで steering は追加しません。kernel
  品質再選択（P6-09c）は steering table 事前作成で
  動作しました（delay400 で約15秒で WAN-B へ、解除
  で復帰）が、kernel 脚全体は F58／F59（上記 P6-08）
  で FAIL、carrier timed 脚は未測定です。
  ED-02b.2／ML-01a と ED-02b.1 は閉じていません。

- **第24弾結果（2026-12-24）：** kernel carrier
  timed failover は PASS（carrier down 再ステア
  欠落1発、最大応答間隔0.42秒、carrier up で
  failback）。AF-XDP IPv6 failover は F60 で未到達
  でした（上記 P6-08）。ED-02b.2／ML-01a と
  ED-02b.1 は閉じていません。

### P6-10 — プラグインスループット／Mutex 観測

- **項目：** ML-04（観測のみ。項目は競合が見えるかで閉じる／
  開いたままかが決まります。解除条件どおり）。
- **サブ項目（パッチ83）：** **P6-10a** VPP+DPDK 計測（ML-04a。ML-04 を閉じる／存続させる唯一の項目）、**P6-10b** VPP+AF-XDP は **N/A（理由は登録簿 ML-04）**。kernel/cradle は N/A（プラグイン無し）。他接続方式・媒体（AF-XDP、netns veth）の数値は観測であって ML-04 の証拠ではありません。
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
- **サブ項目（パッチ83）：** **P6-11a** FRR ライブ適用＋読み戻し＋隣接／セッション＋BGP 読み取り verb、カーネル FIB（ED-02d.1／ED-14a）、**P6-11b** FRR+VPP+AF-XDP linux-cp 脚（ED-02d.2／ED-14b）、**P6-11c** FRR+VPP+DPDK linux-cp 脚（ED-02d.3／ED-14c）、**P6-11d** `FRR_NAME_PREFIX` 確認（ED-02e、脚3）、**P6-11e** FRR+cradle は **N/A（cradle は zebra-rs 必須）**。BGP 読み取り verb の zebra-rs 形式は P6-15e／AG-09b で、FRR 合格は AG-09 を閉じません。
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
  P6-11b の条件は順方向交通＋広告・収束です。`wanNatEnabled=true`
  下で広告 LAN 宛の逆向き開始交通が NAT44 で落ちるのは原典意味論
  （本人決定2026-12-21、登録簿 ED-02d.2）で本脚 N/A、失敗では
  ありません。任意の確認脚（合格条件ではない）：`wanNatEnabled=false`
  （routed WAN）で繰り返し、逆向き開始 ping が通ることを確認。
- **証拠：** 変更前後の vtysh 採取、FIB 採取、フロントエンド
  BGP 表示採取。

## 6. カーネルプレーンブロック

先にスナップショット点 (b)。`edge_dataplane: kernel` で `edge1`
（テストが必要とする場合は `edge2` も）を切り替え、playbook 再実行、
agent `--dataplane kernel`、プレーン変更時の full sync（ユーザー
ガイド 5.1節）。管理 NIC は終始不触です。

### P6-12 — カーネルプレーン：トンネル、NAT/firewall、tc HTB、multilink 操舵

- **項目：** ED-02a.1／ED-02b.1 kernel 脚と、脚7で ED-02a.4
  cradle（互換マトリクスはカーネル描画検証済み、ライブ挙動は
  ED-02 と記載）。
- **サブ項目（パッチ83）：** **P6-12a** kernel トンネル（VXLAN と GRE+xfrm、脚1）、**P6-12b** kernel NAT/firewall（脚2）、**P6-12c** kernel tc HTB QoS（脚3）、**P6-12d** kernel multilink 操舵（脚4）、**P6-12e** kernel IPv6 転送＋LAN-NAT 1:1（脚5、パッチ83新規）、**P6-12f** kernel 品質駆動再選択（脚6、新規）、**P6-12g** cradle で該当脚を繰り返し（脚7。従来は何も閉じない任意スモークだったが、現在は ED-02a.4 の必須証拠実行）。P6-12a〜f 合格は kernel サブ項目のみを合格させ、VPP プレーンについては何も言いません。逆も同様です。
- **手順：**
  1. **トンネル＋線形式。** VXLAN と GRE+xfrm の両形式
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
  5. **IPv6＋LAN-NAT 1:1（パッチ83）。** kernel プレーンで P6-04 を
     繰り返し（ping6/iperf3 `-6`、カーネル FIB 採取）、P6-06 の
     1:1 マッピングを nftables 形式で（双方向、削除で空へ収束）。
  6. **品質駆動再選択（パッチ83）。** P6-09 脚2と同様に WAN-A を
     劣化させ、キャリア喪失時だけでなく適格性により WAN-B へ
     再操舵すること。IPv6 操舵も同様。
  7. **cradle 繰り返し（パッチ83）。** `edge_dataplane: cradle`
     （zebra-rs 制御）に切り替え、脚1〜6を cradle 形式で繰り返し：
     ネイティブブリッジ転送、ハイブリッドのトンネル/firewall/
     LAN-NAT、tc HTB、IPv6。multilink操舵はED-08注入形式で、P6-08d／09d（ED-02b.4）で証明します（本脚では証明しません）。本脚は ED-02a.4 の必須証拠で、
     任意スモークではありません。
- **合格：** 各脚が VPP 対応物と同様に振る舞い、開示済みの差異2件
  （ECMP フローハッシュ、wan-rx は計数のみ）が驚きでなく文書
  どおりに観測される。サブ項目 P6-12a〜g は各自の脚で合否が
  決まります。
- **証拠：** tcpdump カプセル化抜粋、nft/tc/ip-rule 採取、
  iperf3 JSON、再操舵の計時 ping ログ。

### P6-13 — strongSwan IKEv2 ネゴシエーション

- **項目：** ED-02a のプレーン毎 IKEv2 脚。
- **サブ項目（パッチ83）：** **P6-13a** strongSwan PSK 形式・kernel、**P6-13b** strongSwan 証明書形式・kernel（従来「時間が許せば」で PSK 合格が証明書未検証のまま IKEv2 脚を閉じられた。両方必須）、**P6-13c** cradle 上 strongSwan、**P6-13d** VPP+DPDK の VPP ikev2（手順4）、**P6-13e** VPP+AF-XDP の VPP ikev2。合格基準の「両形式」は全5サブ項目を意味します。
- **前提：** 両エッジで `edge_strongswan: true`、カーネル
  （または cradle）プレーン。strongSwan はカーネル系 IKEv2 形式
  です。VPP プレーンの ikev2 プラグインは別脚（手順4）。
- **手順：**
  1. 管理ワークフローで IPsec ピアを設定（P6-13a は PSK 形式、
     P6-13b は証明書形式。その順で両方必須）。適用。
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
- **第19弾結果（2026-12-21）：** P6-13b は両プレーンとも
  PARTIAL——生成・保存・秘匿、VPP local-key 投入、撤回
  クリーンは実機証明済み、交渉は F50 identity 形式で失敗
  （パッチ164でコード修正済み）。残り：単一VM netns範囲の
  kernel 交渉再検証、VPP⇔VPP 証明書交渉と再配布完全証明
  （多VM）。ED-02a.1 は部分合格のまま。
- **第20弾結果（2026-12-22）：** P6-13b kernel は PASS
  （F50 実機解消確認）。描画 remote.id は
  CN=p6-peer-machine、両端 ESTABLISHED/INSTALLED、トンネル
  ping/iperf 双方向、ESP カウンタ増加、冪等再 apply で SA
  維持、秘匿再確認、撤回クリーン。ED-02a.1 の単一VM残件は
  閉じましたが、VPP⇔VPP 証明書交渉と再配布完全証明
  （多VM）で部分合格のままで、kernel⇔VPP 証明書制限も
  存続します。

## 7. zebra-rs ブロック

先にスナップショット点 (c)。

### P6-14 — zebra-rs apt 導入の通し

- **項目：** ED-05、ED-02g。
- **サブ項目（パッチ83）：** **P6-14a** zebra-rs パッケージ apt 通し（ED-05a／ED-02g.1）、**P6-14b** cradle-rs パッケージ apt 通し（ED-05b／ED-02g.2。必須であり、他テストで cradle 選択かどうかで条件付きにはなりません）。
- **手順：** 新規エッジ VM（または zebra 導入前スナップショットに
  戻した `edge2`）で `edge_control_plane: zebrars` の Edge
  Ansible を実行。playbook の keyring＋deb822＋pin の流れが、
  apt 自身でプロジェクトの apt リポジトリから zebra-rs
  `26.12.4` と cradle-rs `1.1.10`（両方必須サブ項目、
  パッチ83）を取得すること。パッチ193以降、pin が apt
  インデックスから消えた場合は同一 URI の直接 `.deb` へ
  SHA256 検証付きでフォールバックし（F63）、導入済み
  パッケージを hold します。どちらの経路を取ったか記録
  すること。後に
  `apt-cache policy zebra-rs cradle-rs`。pin が
  `apt-get upgrade --dry-run` に対して保持されること。
- **合格：** apt がピン版数を単独で導入し、pin がアップグレード
  dry-run を生き延び、zebra-rs サービスが稼働。
- **証拠：** playbook 出力、`apt-cache policy` 採取、サービス状態。

### P6-15 — zebra-rs 静的経路超のライブ読み戻し、BGP 読み取り表面

- **項目：** ED-04、ED-02f。AG-09（zebra-rs BGP 半分。表面採取
  のみ。下記）。
- **サブ項目（パッチ83）：** **P6-15a** zebra-rs 読み戻し一式（OSPF、BGP、prefix/policy、注記落ちノブ）を kernel で（ED-04a／ED-02f.1）、**P6-15b** zebra-rs+VPP+AF-XDP（ED-04b／ED-02f.2）、**P6-15c** zebra-rs+VPP+DPDK（ED-04c／ED-02f.3）、**P6-15d** zebra-rs+cradle（ED-04d／ED-02f.4）、**P6-15e** AG-09 BGP 読み取り表面採取（手順3。単独では登録簿サブ項目を合格させない）。従来このテストはデータプレーン未指定で、単一組み合わせで ED-04 を閉じられました。
- **手順：**
  1. agent を `--plane zebrars` に。管理ワークフローで順に適用：
     静的経路（既知良好ベースライン）、OSPF、ピアへの BGP
     セッション、prefix-set／ポリシー構成。各適用後に
     `vtyctl show "show running-config yaml"` 読み戻しが文書の
     正規化行を含むこと（native YAML 形式。vtysh 形式は
     zebra-rs 26.12.1・26.12.4 とも CLI brace 形式を返す
     ——発見事項 F63。agent 自身がこれを検証し、無ければ
     適用を失敗させます。テストは agent の判定が実態と一致する
     ことを確認）、加えてデーモン状態（隣接／セッション）と
     カーネル FIB。
  2. 写像不能ノブ（send-community、keepalive、multipath-relax、
     priority、カスタム行、route-map 再配布）はプラン注記に
     数えられます。注記がそれらを名指しし、他に黙って消えた
     ものが無いことを確認。
  3. **AG-09b verb 再テスト（パッチ95で実装）：** BGP
     Established 状態で管理ワークフロー
     （`GET /api/devices/{id}/bgp/status?getEdgeData=true`）から
     状態を読み、ピアが Established＋プレフィックス数で
     表示されることを確認。記録用に生の表面
     `vtyctl vtysh -c 'show bgp summary json'` と
     `vtyctl vtysh -c 'show bgp summary'` も採取し、
     zebra-rs 26.12.4 が実際にどちらに答えるかを記録。
     どちらも agent の解析と合わなければ AG-09b に対する
     欠陥であり、合格ではありません。
- **合格：** OSPF/BGP/ポリシー YAML がライブ適用・読み戻しでき、
  注記が落としたノブを全て説明し、BGP 状態 verb が管理
  ワークフロー経由で Established ピアを返す（AG-09b）。
  生の vtyctl 表面も採取する。
- **証拠：** 手順毎の読み戻し採取、プラン注記採取、vtyctl 表面の
  トランスクリプト。

### P6-16 — VPP パケットトレース：verb 再テスト

- **項目：** AG-09（トレース半分）。
- **実装済み（パッチ95）：** `get-device-packet-traces` は
  原典 agent の手順を vppctl で実行します。`clear trace`、
  接続方式毎の候補ノードへ `trace add <入力ノード> N`、
  有界待ち（`timeout` 既定5秒・上限7秒、backend の
  チャネル待ち10秒の内側）、`show trace max N`、
  `clear trace`。返却はヘッダを除いた収集行。本テストは
  その verb の実機再テストで、表面採取ではありません。
- **サブ項目（パッチ83）：** **P6-16a** VPP+AF-XDP トレース verb（AG-09a.1）、**P6-16b** VPP+DPDK トレース verb（AG-09a.2。ノード名・入力アークが接続方式で異なるため一方は他方を証明しない）。
- **手順：** `edge1`（VPP プレーン、P6-03/P6-08 形のトラフィック
  稼働中）で管理ワークフロー
  （`GET /api/devices/{id}/traces?packets=10&timeout=5`）から
  トレースを要求し、実パケットが返ることを確認。
  トラフィック無しでも繰り返す（エラーでなく空リスト）。
  終了後にトレースがオフであることを確認
  （`vppctl show trace` で新規収集が張られていない）。
  稼働中 VPP が受理した候補ノードを記録
  （`vppctl show node` も記録用に）。
- **合格：** 対象接続方式で verb が ping レート交通下で
  実トレース行を返し、トラフィック無し形態は空リストで、
  トレースはオフのまま残る。高レート捕捉は合格条件では
  なく保証外です（F49：VPP AF-XDP 入力捕捉挙動、
  2026-12-21 プローブで verb 欠陥でないと証明、登録簿
  AG-09）。任意の切り分け（合格条件ではない）：iperf 中に
  arm 1000、小パケット高レート、フルサイズ低レートで
  AF-XDP 接続方式上のレートとサイズを分離。名指しエラーや
  ピン版数ビルドに無いノード名は AG-09a.1/a.2 に対する
  欠陥としてトランスクリプト付きで記録。AG-09 には
  AG-09b（P6-15e）も必要です。
- **証拠：** vppctl 全トランスクリプト、トレース出力サンプル、
  フロントエンドエラー採取。

## 8. アプリケーション、アップグレード、Ansible 実走

### P6-17 — Docker アドオンのライブ起動（remotevpn 形式）

- **項目：** ED-02i.1（互換マトリクス：実 Docker/ntopng 起動は
  実ホスト確認項目）。
- **サブ項目（パッチ83）：** 単一形式（ED-02i.1）。ホスト常駐形式は P6-18／ED-02i.2〜i.3 で、P6-17 合格はそれらを縮小しません。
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

- **項目：** ED-02i.2（agent 半分）と ED-02i.3（管理トリガー半分、blocked）。
- **サブ項目（パッチ83）：** **P6-18a** agent 半分・cli 注入（ED-02i.2）、**P6-18b** 管理トリガー半分（ED-02i.3、backend がジョブを送るまで blocked）。cli 注入合格は P6-18a のみで、applications 脚のクローズと記録してはいけません。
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
- **サブ項目（パッチ83）：** **P6-19a** 正常系アップグレード（OP-09a.1）、**P6-19b** チェックサム拒否（OP-09a.2）、**P6-19c** 強制ロールバック（OP-09a.3）、**P6-19d** ダウングレード拒否（OP-09a.4）。4件全て必須。ホスト OS アップグレード（OP-09b）は本テスト外で、P6-19 の結果によらず OP-09 はそれで開いたままです。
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
- **サブ項目（パッチ83）：** **P6-20a** 管理 Ansible 実走（手順1、BE-05 付録残件。setup＋プレースホルダ assert＋登録＋冪等性全件必須）、**P6-20b** aikonlee `setup-26.04.yml`（OP-03a）、**P6-20c** aikonlee `teardown.yml`（OP-03b）。どのサブ項目の合格も他を代替しません。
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

### P6-22 — ハイブリッドプレーン `vpp-dpdk-afpacket-wan`: 構築、ライブシェーピング、撤回、性能（ED-18a）

- **項目:** ED-18a.2（実装証拠）、ED-18a.3（ライブ
  シェーピング）、ED-18a.4（撤回／永続化）、ED-18a.5（性能）。
  設計: [edge/phase5/ed18-wan-af-packet-tc-design.ja.md](edge/phase5/ed18-wan-af-packet-tc-design.ja.md)
  §1・§5・§8。運用者表面はユーザーガイド2.1.1節。番号は
  P6-21 の後に割り当てられましたが、実行順はその前です。
  P6-22 は最後に残る P6-21 teardown の前に実行してください。
  判断 D7 により本プレーンは ED-02 の第5変種ではありません。
  P6-22 の結果は ED-02 サブ項目を一切合格させず、P6-07a/b
  合格をハイブリッドシェーピング検証済みと記録しては
  なりません（逆も同様）。
- **サブ項目（パッチ83）:** **P6-22a** ハイブリッド選択での
  構築／起動収束（前提脚。それ単独では登録簿サブ項目を
  合格させません）、**P6-22b** 検証対象コミットでの
  ED-18a.2 実装証拠監査、**P6-22c** ED-18a.3 実トラフィック
  下のライブシェーピング、**P6-22d** ED-18a.4 撤回、
  プレーン切替、再起動、ウォッチドッグ永続化、**P6-22e**
  ED-18a.5 対象級ハードウェアでの性能計測＋D9 受容判断。
  ED-18 自体にはさらに ED-18b 処分が必要です（判断 D8:
  ED-18a が検証された時にのみ置換済み）。P6-22 のどの脚も
  それを合格させません——登録簿に記録する本人決定です。
- **共通設定:** まずスナップショット（第2節）。ユーザーガイド
  2.1.1節通りに設定します。`edge_dataplane:
  vpp-dpdk-afpacket-wan`、`dpdk_mode: vm-nic`、
  `vpp_pci_devices` は LAN デバイスのみ、
  `edge_af_packet_wan_interfaces` は全 WAN netdev、
  `edge_af_packet_wan_mtu` と `edge_af_packet_wan_offloads`
  は実行時の値を記録（オフロード状態は以下の全結果の一部
  です——判断 D4 は既定でオフロード有効を保つため、GSO 下の
  HTB 会計歪みは想定内であり、平均で消さず記録に見える
  ようにしなければなりません）。管理インタフェースは指定
  済みで、どのリストにも入りません。WAN アドレス設定と QoS
  ポリシーは管理ワークフロー経由で、エッジ上で手作業では
  行いません。実行ポリシーを記録してください。インタフェース
  TX レート、realtime limit percent、キュー重みと DSCP
  rewrite を適用プランから。
- **証拠（全サブ項目）:** サブ項目毎にバンドル1つ、
  `sh scripts/phase6-evidence.sh P6-22a ~/phase6-results`
  （b–e も同様）と、下記の脚固有採取。バンドルの tc 採取は
  統計なしで qdisc／クラス／フィルタを列挙するため、
  クラスカウンタ証拠は常にトラフィックを挟む明示ペアです。
  `tc -s class show dev <wan-netdev>`、
  `tc -s qdisc show dev <wan-netdev>`、
  `tc -s filter show dev <wan-netdev>` を前後で。各脚開始時に
  `ethtool -k <wan-netdev>`（オフロード状態）、
  `ip -d link show <wan-netdev>`（MTU、ドライバ状態）、
  `vppctl show hardware-interfaces`（af-packet 同一性と有効
  機能リスト）も採取してください。カウンタペア、iperf3 `-J`
  出力、DSCP tcpdump 抜粋は第3節に従います。バンドルや抜粋に
  デバイストークンを含めてはなりません。

**P6-22a — 構築／起動。**手順: (1) ハイブリッド選択で Edge
Ansible 実行。収束＋冪等性（2回目: 変更なし）。(2) 所有権
確認: LAN NIC は `vfio-pci` 上（`lspci -k`）、列挙 WAN
netdev はカーネルドライバ上でグローバル IP アドレス無し、
MTU とオフロードは設定通り、管理 SSH は終始応答。(3) VPP 内
確認: 各 af-packet インタフェースが存在し、
`show hardware-interfaces` に `Linux PACKET socket interface
<netdev>` 同一性があり `qdisc-bpass-enabled` 機能が無い
（バイパス無効は作成から仮定せずこの詳細で証明）、linux-cp
tap ペアが存在。(4) 管理ワークフロー経由で WAN アドレス設定
と QoS ポリシーを適用。適用版数が進み、プランは物理 netdev
名に HTB ツリーを描画し、プラン注記は af-packet WAN の
スケジューリング行を落としたものとして**数えません**。
(5) ベースライントラフィック: クライアントから対向へ WAN
越し ping（v4、設定時は v6）。合格: 上記全て、管理経路に
触れていないこと。いずれかの段階での拒否は逐語記録して
ください。違反者を名指しする拒否は誤設定に対する正しい
挙動であり、プレイブック所有のホスト状態を手で直して初めて
成功する構築は合格ではなく所見です。証拠: プレイブック出力
（両実行）、所有権／MTU／オフロード採取、VPP インタフェース
詳細、適用プラン抜粋。

**P6-22b — ED-18a.2 証拠監査。**検証対象の正確なコミットで
実装ゲートを再実行し記録します。agent 単体テスト
（enum／parse、dump 解析、事前検査拒否、HTB 変換 golden
fixture と注記数、撤回／ウォッチドッグ収束と名指しエラー
fixture）、Ansible 構文／描画／拒否 fixture
（`scripts/test-af-packet-wan-ansible.sh`）、vfio-bind
スクリプト検査。合格: 記録コミットで全ゲート緑、テスト数を
記録。その場合の登録簿効果は「ED-18a.2 合格」のみです——
本脚は単体／描画証拠であり、ライブ脚を一切合格させません。
媒体を記録してください（サンドボックス／CI が正当なのは
P6-22 の中で本脚だけです）。証拠: ゲートコマンド出力または
CI 実行参照、コミットハッシュ。

**P6-22c — ED-18a.3 ライブシェーピング。**機構脚です。単一
VM＋netns ラボで足ります（12.5節）。媒体を記録してください。
本脚の性能数値に意味はありません（それは P6-22e）。まず
ポリシー TX レートを観測した未シェーピング WAN レートより
十分低く設定してください（未シェーピングレートを計測・記録）。
さもなければ以下の全上限は HTB でなくラボを計ります。全脚が
必須です。クラスカウンタ（`tc -s class show` ペア）が全脚の
証明です——**ツリー存在（トラフィック無しの
`tc qdisc/class show`）は何も証明せず何も合格させません**。
qdisc バイパスが有効のままでも同じツリーが見え、何も
スケジュールしないからです。

1. *DSCP 毎にクラスカウンタが動く。* 少なくとも realtime
   キュー、データキュー2つ、無マークトラフィックの分類
   フローを1つずつ実行。各フローのバイトはそのリーフクラス
   （固定キュー順で 1:10–1:14）に入り、他には入りません。
2. *realtime limit percent。* データフローで WAN を飽和させ
   ながら、realtime 分類フローが上限超を提示: realtime
   クラスカウンタレートが limit% × TX レートに保たれます
   （計測レートと判断した許容差を記録。D4 でオフロード
   有効の場合、小パケットトラフィックを使うか、GSO 歪みが
   本脚を決めない理由を記録——歪みで上限が判断不能なら、
   本脚はその理由で blocked であり、合格ではありません）。
   競合負荷下の realtime レイテンシ（realtime DSCP の ping）
   を支持証拠として記録します。
3. *借用。* データクラス1つ単独では、他クラスが空いている
   時に保証分け前（rate × weight/Σweight）を超えて TX
   レートへ向かいます。データクラス2つが同時に飽和すると
   重み比例で分け合います。両半分が必須です。
4. *デフォルトクラス。* 無マークトラフィック（DSCP 0、分類
   無し）は best-effort／デフォルトクラスカウンタに入り、
   マーク済みキューには入りません。
5. *バイパス無効のカウンタ証明。* 計測区間で HTB ルート／
   クラスバイトカウンタが WAN 送出バイトを説明します（物理
   netdev TX カウンタと対向の受信バイトと比較し、3つ全てを
   記録）。トラフィックが流れているのにクラスカウンタが
   止まっているのは黙った無操作の失敗です。失敗とし、
   `show hardware-interfaces` 機能リストを併記してください。
6. *トンネル形式毎の外側ヘッダマーキング。* 本配備で使用中の
   各トンネル形式（VXLAN、GRE、IPsec——形式を名指し）に
   ついて、分類済み内側フローをトンネル経由で送り、両半分を
   証明します。WAN netdev の tcpdump が**外側**ヘッダに期待
   DSCP を示し、期待 HTB クラスカウンタが動きます。使用して
   いない形式は名前付き N/A と記録します。外側ヘッダがマーク
   を運ばない形式はデフォルトクラスに落ち、所見です——その
   形式の脚は、マークが伝播するか、その形式向けの数えて
   開示する注記が存在しプランで観測されるまで合格しません。
7. *プローブマーキング。* 品質モニタのプローブは CS6 で
   送出します（WAN netdev の tcpdump および／または制御
   クラスカウンタ移動）。実行時のポリシー control-signaling
   rewrite を記録してください——CS6 から書き換えるポリシーは
   プローブを捕捉せず、その留保は隠さず記録します。

合格: 脚1–7全てがカウンタペア（指示箇所ではワイヤ採取）で
証明されること。証拠: 脚毎のカウンタペア、iperf3 JSON、
DSCP tcpdump 抜粋（内側分類とトンネル外側ヘッダ）、
未シェーピングレートベースライン、実行ポリシー。

**P6-22d — ED-18a.4 撤回と永続化。**手順。終始管理 SSH を
監視します（決して落ちてはならず、管理 netdev に HTB ツリーが
現れてはなりません。各段階で `tc qdisc show dev <mgmt>` を
採取）。(1) 管理ワークフロー経由で QoS ポリシーを除去。
HTB ツリーは物理 netdev から消え（`tc qdisc/class show`）、
トラフィックは未シェーピングで流れ続け、ポリシー再適用で
ツリーが戻ります（適用／除去／再適用の冪等性をライブで）。
(2) プレーンを離れる切替: 切替実行では
`edge_af_packet_wan_interfaces` を埋めたまま、旧 WAN
デバイスを `vpp_pci_devices` に再列挙して `vpp-dpdk` を選ぶ
Ansible 再実行。netdev に孤児 HTB qdisc は残らず、af-packet
インタフェースは消え、vfio 束縛が復元し、agent の full sync
が収束します。ハイブリッド選択へ戻して再適用。ツリーと
シェーピングが戻ります（P6-22c 脚1のカウンタペア1つで
スポット確認）。(3) 再起動: af-packet インタフェースは
startup exec で再作成され、agent は再同期し、HTB ツリーは
運用者介入なしに再適用され、アドレス設定とトラフィックが
回復します。(4) ウォッチドッグ: af-packet インタフェース
無しで VPP を再起動（または稼働中 VPP の下で1つ削除）。
agent は名指し `af-packet-unverified` エラー状態に入り、
部分復元を試みず、インタフェース復帰時に——事前検査が
バイパス無効を再検証して——復元します。合格: 4脚全て、
終始管理経路に触れていないこと。証拠: 各脚前後の qdisc
採取、両切替のプレイブック出力、ウォッチドッグ出入りの
ジャーナル抜粋（トークン値なし）、再起動後バンドル。

**P6-22e — ED-18a.5 性能と D9 判断。**対象級ハードウェア
のみです。VM や netns の数値は観測であり、どれほど良く
見えても**本脚を合格させません**。同じ箱・同じ NIC で、
3選択——`vpp-dpdk`、`vpp-af-xdp`、
`vpp-dpdk-afpacket-wan`（QoS ポリシー適用でシェーピング
済みと未シェーピング。D4 既定を見直すなら
`edge_af_packet_wan_offloads: "off"` 変種も追加）——について
WAN スループット、パケット毎秒、CPU を計測します。CPU は
VPP ワーカとカーネル softirq／HTB を分けて記録します。
ハイブリッドのコストは両方にあるからです。パケットサイズは
少なくとも64、512、1500バイト（ジャンボなら設定 MTU も）、
ストリーム数とトンネル形式（あれば）を計測毎に明示します。
結果は [edge/phase5/phase5-dataplane-performance.md](edge/phase5/phase5-dataplane-performance.md)
の形式で記録します。計測毎に1行、計測値とその条件／出典を
並べて——箱と CPU、NIC とドライバ、カーネルとピン留め VPP
版数、コア配置と IRQ アフィニティ、キュー数、MTU、
オフロード状態、WAN を計測した回線／リンクレート。条件の
無い数値は計測ではありません（第9節）。D9 受容基準はこの
証拠が存在するまで意図的に未設定です。計測時にここへ記録
してください。

| 項目 | 値 |
|---|---|
| D9 受容基準（本人、a.5 証拠とともに設定） | |
| 計測ハイブリッド上限と基準の比較 | |
| 判定: supported / experimental（本人決定、日付） | |

合格: 比較可能な計測集合が条件付きで完全記録され、**かつ**
D9 基準と判定が上記と登録簿に記録されること。D9 項目が
空白のまま記録された計測は ED-18a.5 を開いたままにし、
D9 判断待ちと名指しします——数値単独では脚を合格させず、
判定が存在する前に「supported」主張を
[compatibility.ja.md](compatibility.ja.md) へ転記しては
なりません。証拠: 上記計測表、iperf3／pps ツール出力、
CPU 採取、選択毎のバンドル。

### P6-21 — Edge teardown 実走（最後）

- **項目：** OP-04。
- **サブ項目（パッチ83）：** **P6-21a** DPDK バインド済み導入後の teardown（OP-04a）、**P6-21b** 非 DPDK 導入（kernel／VPP+AF-XDP／cradle）後の teardown（OP-04b）。DPDK 形式のみの記録では OP-04 は開いたままです。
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

実行毎、**サブ項目毎に1行**（パッチ83）。必須変種全件に各自の行が
あり、N/A サブ項目も含みます（結果欄に理由付き N/A を事前記入し、
変種が不在ではなく処分済みであることを見える形にします）。この表を
実行記録（証拠バンドルと共に保管する日付付きファイル）へコピー
してください。結果を本ランブックへ編集してはいけません。一部
サブ項目のみ実行した実行では他は空欄／blocked のままにします。
空欄は合格を意味しません。

実行ヘッダ（実行毎1回）：

| フィールド | 値 |
|---|---|
| 日付／実施者 | |
| reflexion コミット（agent/backend ビルド元） | |
| reflexion 版数／プロトコル／golden master リビジョン | `0.1.0` / `6.5.1` / `6.5.1-reflexion.1`（変われば更新） |
| 観測ピン | 導入済み VPP / FRR / zebra-rs / cradle-rs 版数 |
| トポロジ／媒体 | 複数 VM、または単一 VM netns 版（第12節） |
| VM 形状 | マシン毎 vCPU/RAM、VirtualBox 版数 |
| 取得スナップショット名 | |

サブ項目毎：

| サブ項目 | 日付 | プレーン（制御 × データ）／形式 | 結果（pass / fail / blocked / N/A） | 主要測定値 | 証拠バンドル | 登録簿への効果 |
|---|---|---|---|---|---|---|
| P6-01a | | FRR × VPP+DPDK | | | | |
| P6-01b | | FRR × kernel | | | | |
| P6-01c | | FRR × VPP+AF-XDP | | | | |
| P6-01d | | zebra-rs × cradle | | | | |
| P6-02a | | VPP+DPDK, VM NIC | | | | |
| P6-02b | | VPP+DPDK, physical NIC | | | | |
| P6-03a | | FRR × VPP+DPDK | | | | |
| P6-03b | | FRR × VPP+AF-XDP | | | | |
| P6-03c | | FRR × kernel | | | | |
| P6-03d | | zebra-rs × cradle | | | | |
| P6-04a | | FRR × VPP+DPDK | | | | |
| P6-04b | | FRR × VPP+AF-XDP | | | | |
| P6-04c | | FRR × kernel | | | | |
| P6-04d | | zebra-rs × cradle | | | | |
| P6-05a | | FRR × VPP+DPDK | | | | |
| P6-05b | | FRR × VPP+AF-XDP | | | | |
| P6-05c | | FRR × kernel VXLAN | | | | |
| P6-05d | | FRR × kernel GRE+xfrm | | | | |
| P6-05e | | zebra-rs × cradle | | | | |
| P6-05f | | managed both ends | | | | |
| P6-06a | | FRR × VPP+DPDK | | | | |
| P6-06b | | FRR × VPP+AF-XDP | | | | |
| P6-06c | | FRR × kernel | | | | |
| P6-06d | | zebra-rs × cradle | | | | |
| P6-07a | | FRR × VPP+DPDK | | | | |
| P6-07b | | FRR × VPP+AF-XDP | | | | |
| P6-07c | | FRR × kernel | | | | |
| P6-07d | | zebra-rs × cradle | | | | |
| P6-08a | | FRR × VPP+DPDK | | | | |
| P6-08b | | FRR × VPP+AF-XDP | | | | |
| P6-08c | | FRR × kernel | | | | |
| P6-08d | | zebra-rs × cradle multilink（ED-02b.4） | | | | |
| P6-08e | | managed both ends | | | | |
| P6-09a | | FRR × VPP+DPDK | | | | |
| P6-09b | | FRR × VPP+AF-XDP | | | | |
| P6-09c | | FRR × kernel | | | | |
| P6-09d | | zebra-rs × cradle failover／品質（ED-02b.4） | | | | |
| P6-10a | | VPP+DPDK | | | | |
| P6-10b | | VPP+AF-XDP — N/A (ML-04) | | | | |
| P6-11a | | FRR × kernel | | | | |
| P6-11b | | FRR × VPP+AF-XDP | | | | |
| P6-11c | | FRR × VPP+DPDK | | | | |
| P6-11d | | FRR name prefix | | | | |
| P6-11e | | FRR × cradle — N/A | | | | |
| P6-12a | | FRR × kernel tunnels | | | | |
| P6-12b | | FRR × kernel NAT/FW | | | | |
| P6-12c | | FRR × kernel tc HTB | | | | |
| P6-12d | | FRR × kernel steering | | | | |
| P6-12e | | FRR × kernel IPv6/LAN-NAT | | | | |
| P6-12f | | FRR × kernel quality | | | | |
| P6-12g | | zebra-rs × cradle | | | | |
| P6-13a | | strongSwan PSK × kernel | | | | |
| P6-13b | | strongSwan cert × kernel | | | | |
| P6-13c | | strongSwan × cradle | | | | |
| P6-13d | | VPP ikev2 × DPDK | | | | |
| P6-13e | | VPP ikev2 × AF-XDP | | | | |
| P6-14a | | zebra-rs apt | | | | |
| P6-14b | | cradle-rs apt | | | | |
| P6-15a | | zebra-rs × kernel | | | | |
| P6-15b | | zebra-rs × VPP+AF-XDP | | | | |
| P6-15c | | zebra-rs × VPP+DPDK | | | | |
| P6-15d | | zebra-rs × cradle | | | | |
| P6-15e | | AG-09 BGP surface | | | | |
| P6-16a | | VPP+AF-XDP traces | | | | |
| P6-16b | | VPP+DPDK traces | | | | |
| P6-17 | | Docker addon | | | | |
| P6-18a | | ntopng agent half | | | | |
| P6-18b | | ntopng mgmt half | | | | |
| P6-19a | | upgrade happy path | | | | |
| P6-19b | | checksum refusal | | | | |
| P6-19c | | forced rollback | | | | |
| P6-19d | | downgrade refusal | | | | |
| P6-20a | | management Ansible | | | | |
| P6-20b | | aikonlee setup-26.04 | | | | |
| P6-20c | | aikonlee teardown | | | | |
| P6-22a | | FRR × VPP+DPDK/af-packet WAN 構築 | | | | |
| P6-22b | | ED-18a.2 証拠監査（コミット: ） | | | | |
| P6-22c | | ED-18a.3 ライブシェーピング（媒体: ） | | | | |
| P6-22d | | ED-18a.4 撤回／永続化 | | | | |
| P6-22e | | ED-18a.5 性能＋D9（ハードウェア: ） | | | | |
| P6-21a | | teardown, DPDK install | | | | |
| P6-21b | | teardown, non-DPDK install | | | | |

「登録簿への効果」は記録時点で登録簿自身の言葉で、サブ項目粒度で
書きます。例：「ED-02c.1 合格。ED-02 は c.2 と .3 サブ項目で
開いたまま」「ML-01a 合格（netns、veth）。ML-01 は ML-01b/ML-01c で
開いたまま」「AG-09 不変——表面採取済み、実装依然必要」。親項目を
クローズと書けるのは、その行で最後の必須サブ項目が完了した場合
のみで、効果欄にそれを閉じたサブ項目を列挙します。fail は所見と
生むフォローアップ項目を、blocked はブロッカーを記録します。
測定値には条件（パケットサイズ、ストリーム数、vCPU、媒体）を
付けます。条件の無い数値は測定ではありません。

## 10. 結果の反映

実行後（部分実行も記録します）：

1. [open-items.ja.md](open-items.ja.md) と英語版を更新：結果表
   どおり各**サブ項目**を合格／失敗／blocked と記録し、実行日・
   媒体・証拠所在を引用。親項目が解決済み付録へ移るのは必須
   サブ項目全件が合格した（または主張縮小を伴う決定で N/A と
   記録された）場合のみで、それまでは残存サブ項目を名指しして
   親を残します。見出し件数は親が実際に閉じた時だけ変わります。
2. [compatibility.ja.md](compatibility.ja.md) と英語版を更新：
   検証境界節とプレーン／機能表の主張を「未検証」から、日付と
   条件付きの測定済み記述へ移します。証拠が示す範囲を超えません。
3. 利用者から見える主張が変われば CHANGELOG `[Unreleased]` に
   項目を追加（changelog 自身の規律）。
4. 見つけた欠陥は証拠バンドル付きで新規登録簿項目または issue
   として起票。Phase 6 の失敗は所見であり、省略する恥では
   ありません。

## 11. カバレッジマップ

| 登録簿サブ項目 | テストサブ項目 | 合格条件 |
|---|---|---|
| ED-02a.1 kernel トラフィック一式 | P6-03c、P6-04c、P6-05c、P6-05d、P6-06c、P6-07c、P6-12a〜f、P6-13a、P6-13b | 転送/NAT/firewall/IPv6/両トンネル形式/LAN-NAT/QoS/strongSwan PSK＋証明書が kernel で全て合格 |
| ED-02a.2 VPP+AF-XDP 一式 | P6-03b、P6-04b、P6-05b、P6-06b、P6-07b、P6-13e | 同じ話題一式を VPP 形式・AF-XDP 接続で |
| ED-02a.3 VPP+DPDK 一式 | P6-03a、P6-04a、P6-05a、P6-06a、P6-07a、P6-13d | 同じ話題一式を VPP 形式・DPDK 接続で |
| ED-02a.4 cradle 一式 | P6-03d、P6-04d、P6-05e、P6-06d、P6-07d、P6-12g、P6-13c | ネイティブブリッジ＋開示付きハイブリッド形式がライブ合格 |
| ED-02a.5 両端管理 | P6-05f、P6-08e | 登録済み2エッジ、鏡像適用、方向独立性 |
| ED-02b.1 kernel multilink | P6-08c、P6-09c | 操舵、フェイルオーバ、品質再選択、IPv6、ECMP 形式記録 |
| ED-02b.2 / ML-01a AF-XDP multilink | P6-08b、P6-09b | AF-XDP 接続で話題一式 |
| ED-02b.3 / ML-01b DPDK multilink | P6-08a、P6-09a | DPDK 接続で話題一式 |
| ED-02b.4 cradle multilink | P6-08d、P6-09d | ED-08a／b実装済み（パッチ98）のため必須：cradle上の品質／failover／IPv6／ECMP／トンネル出口の話題一式 |
| ML-01c 両端方向 | P6-08e | ED-02a.5 と同じ |
| ED-02c.1 DPDK バインド・VM NIC | P6-02a | バインドが再起動を生き延びる |
| ED-02c.2 / OP-08b DPDK バインド・物理 NIC | P6-02b | ベアメタルで PMD/IOMMU/hugepages |
| ED-02d.1 / ED-14a FRR カーネル FIB | P6-11a | 適用＋読み戻し＋隣接／セッション＋BGP verb がライブ |
| ED-02d.2 / ED-14b FRR+AF-XDP | P6-11b | linux-cp 経路が VPP に見える（AF-XDP） |
| ED-02d.3 / ED-14c FRR+DPDK | P6-11c | linux-cp 経路が VPP に見える（DPDK） |
| ED-02e `FRR_NAME_PREFIX` | P6-11d | ライブデーモンで名前確認 |
| ED-02f.1〜f.4 / ED-04a〜d zebra-rs 読み戻し | P6-15a〜d | kernel、AF-XDP、DPDK、cradle の**各々**で OSPF/BGP/policy/注記をライブ読み戻し |
| ED-02g.1 / ED-05a zebra-rs apt | P6-14a | apt がピン版数 zebra-rs を単独導入 |
| ED-02g.2 / ED-05b cradle-rs apt | P6-14b | apt がピン版数 cradle-rs を単独導入 |
| ED-02h.1〜h.4 Edge Ansible 収束 | P6-01a〜d | 現行ツリーが**各**プレーン選択で収束＋冪等 |
| ED-02i.1 Docker アドオン | P6-17 | ジョブ経路でライフサイクル |
| ED-02i.2 ntopng agent 半分 | P6-18a | cli 注入ライフサイクル＋tap＋観測トラフィック |
| ED-02i.3 ntopng 管理半分 | P6-18b | backend トリガー導入——現在 **blocked** |
| ML-04a Mutex 計測（DPDK） | P6-10a | 測定表を記録。条件次第で閉じる／残す |
| ML-04b Mutex（AF-XDP） | P6-10b | **N/A**——理由は登録簿 ML-04 |
| AG-09a.1 トレース AF-XDP | P6-16a＋実装 | **本実行単独では閉じない**——手順の後、verb＋再テスト |
| AG-09a.2 トレース DPDK | P6-16b＋実装 | **本実行単独では閉じない**——a.1 同様、DPDK 接続で |
| AG-09b zebra-rs BGP verb | P6-15e＋実装 | **本実行単独では閉じない**——表面の後、verb＋再テスト |
| OP-03a aikonlee setup-26.04 | P6-20b | 実地通し |
| OP-03b aikonlee teardown | P6-20c | ライブ teardown が setup 生成物を除去 |
| OP-04a Edge teardown（DPDK 導入） | P6-21a | teardown ライブ、NIC アンバインド |
| OP-04b Edge teardown（非 DPDK 導入） | P6-21b | teardown ライブ、ホスト復元 |
| OP-09a.1〜a.4 ライブアップグレード訓練 | P6-19a〜d | 4挙動全てライブ（ホスト OS 半分 OP-09b は開いたまま） |
| 管理 Ansible 実走（BE-05 付録残件） | P6-20a | setup ライブ＋assert 証明＋登録＋冪等性 |
| ED-18a.2 実装証拠 | P6-22b | 記録コミットで手順1–4ゲート緑。ライブ脚は合格させない |
| ED-18a.3 ライブシェーピング | P6-22c（P6-22a の後） | HTB クラスカウンタが DSCP 毎スケジューリング、realtime limit%、借用、デフォルトクラス、バイパス無効、トンネル形式毎外側ヘッダマーキングを証明 |
| ED-18a.4 撤回／永続化 | P6-22d | ポリシー除去、プレーン切替往復、再起動、ウォッチドッグ名指しエラー状態。管理に触れない |
| ED-18a.5 性能＋D9 | P6-22e | 対象級ハードウェアで条件付き比較計測を記録し、本人の D9 基準／判定を記録。VM 数値は不合格 |

親項目（ED-02、ML-01、ED-04、ED-05、ED-14、AG-09、OP-03、
OP-04、OP-09）は、上表で自らに属する行全件が合格した時だけ
閉じます。本表がチェックリストであり、部分合格の親は残存
サブ項目で記録し、名指しなしの「縮小」とは記録しません。

設計として Phase 6 の対象外：BE-01a/b（実 Turnstile キー必要）、
ED-08a/b（cradle multilink 操舵——表面が存在しない）、
ED-09a〜c（SRv6 変換範囲——要件必要）、ED-18b 処分（D8 による本人決定で、ED-18a 検証時に取る。ED-18a.2–a.5 は上記 P6-22）、
FE-01a/b、AG-11a/b、ML-06a/b、OP-01、OP-05a〜c、OP-07a〜e、
OP-08a/c（判断、トリガー、または本ラボに無いハードウェア。
OP-08b は ED-02c.2 として上表にあります）。cradle プレーンは
もはや P6-12 枠内の任意スモークではありません。P6-12g と上記
cradle サブ項目は ED-02a.4 の必須証拠で、各自のテンプレート行に
記録します。

## 12. 単一 VM 版（network namespace）

第1節の複数 VM トポロジは `client1`、`edge2`、`client2` が
VirtualBox マシンとして存在することを前提とします。既存のエッジ
VM しか使えない場合でも、DPDK 経路以外はその1台の中で実行
できます。他のマシンは veth ペアでホスト namespace に接続された
network namespace になり、リンク劣化は別途のブリッジ VM では
なく対向側の `tc netem` になります。本節はその単一 VM 版です。
上記の手順を拡張するもので、別ランブックに分岐させるものでは
ありません。アドレス計画（1.3節）、証拠の規律（第3節）、結果
テンプレート（第9節）、合否基準は、12.5節の対応表が「媒体に
より数値の意味が変わる」と明記する場合を除き、そのまま有効です。

単一 VM 版の実行は結果テンプレートにその旨を記録してください
（トポロジの行：「単一 VM netns 版、第12節」）。クローズ規律
（第3節）下では、単一 VM 版実行は kernel（.1）と VPP+AF-XDP（.2）
サブ項目、および ED-18a.3/a.4 機構脚（P6-22c/d、12.5節の
条件付き）を合格させられますが（媒体記録）、VPP+DPDK（.3）
サブ項目、ED-02a.5/ML-01c（両端管理）、ED-02c.2（物理 NIC）、
ML-04a（性能）は決して合格させられません。それらは単一 VM 版が
全て成功した後も名指しで開いたままで、親項目は閉じません。

### 12.1 単一 VM 版で証明できること／できないこと

- **機能挙動：可能。** 転送、NAT、firewall、QoS マーキング／
  ポリシング、トンネルカプセル化、multilink の選択／
  フェイルオーバ／品質再選択、ルーティングデーモンの隣接と
  読み戻し、IKEv2 ネゴシエーション、アドオンのライフサイクル、
  アップグレード訓練は、いずれも仮想 NIC 上と同じく veth ペア
  上で動作します。検証対象のコード経路は差異を知りません。
- **性能数値：不可。** veth のスループット、namespace の
  スケジューリング、共有される 4 vCPU の予算が、NIC や
  multilink プラグインの Mutex よりずっと手前で全てのレートを
  律速します。フェイルオーバの*中断時間*は意味を持ちます
  （帯域ではなく検知と再選択を測るため）が、スループット、
  pps、Mutex 競合の数値は意味を持たず、意味を持つかのように
  記録してはいけません（P6-10 はハードウェア／第2 VM の項目の
  ままです）。
- **DPDK：不可。** DPDK バインド済み NIC には、ブリッジや
  namespace への veth 接続に使えるカーネル netdev がありません。
  P6-02（PMD バインド自体）は VM の virtio NIC でそのまま実行
  できますが、DPDK データプレーンを要するトラフィック脚は
  複数 VM トポロジか実ハードウェアが必要です。したがって以下の
  VPP プレーン脚は、12.3節の事前確認を条件に、veth ホスト端に
  対する `vpp-af-xdp` プレーンで実行します。ピン版数ビルドで
  veth 上の AF_XDP が上がらない場合、それらの脚は本版では
  **blocked** であり、その旨を記録します。黙ってカーネル
  プレーン合格に変換してはいけません。

### 12.2 トポロジ

ホスト namespace は `edge1` のままで不変です：backend、登録済み
agent、管理 NAT NIC（カーネル所有、ラボのいかなるリストにも
入らない——以下のスクリプトは構造上触れられません）。3つの
namespace が他のマシンを演じます。

| Namespace | 役割 | インタフェース |
|---|---|---|
| `p6-client1` | `client1` | `eth0` ↔ ホスト `p6-lan1` |
| `p6-edge2` | `edge2`（素の Linux、下記参照） | `wan-a` ↔ ホスト `p6-wan-a`、`wan-b` ↔ ホスト `p6-wan-b`、`lan2` ↔ `p6-client2:eth0` |
| `p6-client2` | `client2` | `eth0` ↔ `p6-edge2:lan2` |

アドレスは1.3節の逐語どおりです：`client1`
`192.168.50.10/24`＋`fd00:50::10/64`、ゲートウェイはエッジ
`.1`/`::1`。対向 `wan-a` `10.10.1.2/30`＋`fd00:a::2/64`、
`wan-b` `10.10.2.2/30`＋`fd00:b::2/64`、`lan2`
`192.168.60.1/24`＋`fd00:60::1/64`。`client2`
`192.168.60.10/24`＋`fd00:60::10/64`。対向 namespace はその
LAN と両 WAN の間で転送し、`lan1` への戻り経路を両 WAN に
持ちます（`wan-b` は高メトリック——検証対象の経路選択は
edge1 の egress ポリシーであり、対向側は素のルーティングです）。

**対向は第2の登録デバイスではありません。** veth インタ
フェースには PCI/USB の sysfs パスが無いため `devId` が導出
されず、agent は登録時にそれを飛ばします（原典 agent が仮想
インタフェースに適用するのと同じ規則）。捏造するための
インタフェース上書き設定も存在しません。したがって
`p6-edge2` はトンネル、ルーティング隣接、IKEv2 を素の Linux
として終端します（カーネル VXLAN/GRE、namespace 内の FRR
または zebra-rs、strongSwan）。遠端として手で設定します。
本版で証明できないのは*両端管理*の形です：1つの backend から
鏡像設定を適用する2台の reflexion デバイス。合否基準が両
エッジのポリシーに言及するテストは12.5節で適応されます。両端
サブ項目（ED-02a.5、ML-01c、P6-05f、P6-08e）は単一 VM 版実行後も
開いたままで、残存として名指しします。

トラフィックツール（1.4節）は namespace 内で実行します：
`iperf3 -s` は `p6-client2`、`iperf3 -c` とタイムスタンプ付き
フェイルオーバ `ping` は `p6-client1`、`tcpdump` は namespace
インタフェースとホスト veth 端。全 namespace がホスト時計を
共有するため、1.4節のフェイルオーバ計時規律はここでは弱く
なるのではなく容易になります。

### 12.3 構築、プレーン選択、撤去

```sh
sudo sh scripts/phase6-netns.sh setup     # 冪等
sh scripts/phase6-netns.sh status
sudo sh scripts/phase6-netns.sh teardown  # setup が記録したものだけを削除
```

ヘルパー（[../scripts/phase6-netns.sh](../scripts/phase6-netns.sh)）
は namespace と veth ペアを作成し、対向側のアドレス／経路／
転送を設定し、ホスト veth 端（`p6-lan1`、`p6-wan-a`、
`p6-wan-b`）は up だが**アドレス無し**のままにします。エッジ
インタフェースへのアドレス付けは、1.3節と同様、管理ワーク
フローの仕事だからです。作成した全オブジェクトを
`/run/phase6-netns.state` に記録し、teardown は記録された
オブジェクトだけを削除して従前状態を復元します。記録して
いない既存の `p6-` オブジェクトの採用は拒否し、固定の `p6-`
名以外のインタフェースには一切触れません。拒否を明示的に
確認したい場合は `P6_MGMT_IF=<管理インタフェース>` を設定
してください。

**ラボ veth のオフロードは無効です（発見事項 F22）。**
`setup` は全てのラボ veth 端（ホスト側・namespace 側とも）
で tx チェックサム／TSO／GSO／GRO を無効化し
（`ethtool -K <if> tx off tso off gso off gro off`）、
実行のたびに再主張し、できなければ明示的に失敗します。
これは見た目の問題ではなく必須条件です。veth 対向は
チェックサムオフロードを広告するため、namespace の
カーネルは TCP/UDP フレームを部分チェックサム
（`CHECKSUM_PARTIAL`——フィールドには疑似ヘッダの和だけ
が入る）のまま送り、受信側での完成を期待します。
カーネルプレーンはそのメタデータを理解するので P6-03c
は合格しましたが、AF-XDP プログラムはホストスタックが
見る前にフレームを取り、VPP NAT44 が部分フィールドを
完全なチェックサムとして増分更新するため、対向
クライアントが SYN を落とします（`cksum incorrect`、
SYN-ACK 無し。疑似ヘッダの無い ICMP は通ります——
第4弾）。これは製品欠陥ではなくラボ起因です。実 NIC
では送信側がワイヤ上でチェックサムを完成させてから
AF-XDP がフレームを受け取ります。AF-XDP トラフィック脚
の前に確認してください：`ethtool -k p6-lan1`（および
namespace 側）で tx-checksumming／TSO／GSO／GRO が off
であること、対向クライアントで `tcpdump -vv` により
SYN を捕捉しチェックサムが検証できること。劣化と
キャリア制御：

```sh
sudo sh scripts/phase6-netns.sh netem wan-a delay400   # 400ms＋5%損失、対向 egress
sudo sh scripts/phase6-netns.sh netem wan-a clear
sudo sh scripts/phase6-netns.sh carrier wan-a down     # ケーブル切断の再現
sudo sh scripts/phase6-netns.sh carrier wan-a up
sudo sh scripts/phase6-netns.sh exec client1 ping -D -i 0.2 192.168.60.10
```

netem プロファイル：`mild`（50ms±10ms、0.5%損失）、
`delay400`（400ms、5%損失——既定の品質上限を超える P6-09 の
脚）、`jitter`（100ms±50ms）、`loss`（10%）。劣化は既定で
対向 namespace の edge1 向け egress に適用されます。これは
品質モニタがリンク上で測るものであり、edge1 自身の tc ツリー
（P6-12 の HTB 脚）には触れません。`--both` は edge1 の
egress も劣化させ、ホスト veth 端の qdisc を置き換えるため、
HTB 脚とは決して併用しないでください。

**プレーン選択と順序。** virtio NIC が導入時の DPDK バインド
状態にあるうちに、まず P6-02 を実行します。その後、トラ
フィック脚の前に、第6節と同様に Edge Ansible で VM を検証
対象プレーンへ移します（カーネルブロックは
`edge_dataplane: kernel`、VPP プレーン脚は
`edge_dataplane: vpp-af-xdp` かつ
`edge_af_xdp_interfaces: [p6-lan1, p6-wan-a, p6-wan-b]`）。
playbook 実行で外れない場合は、同じ `vpp_pci_devices` リスト
で teardown して DPDK NIC をアンバインドします。プレーン
切替毎にスナップショットを取ります（第2節）。namespace ラボ
自体は再起動後に `setup` で再作成でき、スナップショットは
不要です。

**再作成したラボ veth には VPP 再起動が必要です（発見事項
F23）。** AF_XDP ソケットは VPP 起動時に存在した veth
インスタンスに束縛されます。VPP が稼働したままラボを
撤去・再作成すると（同名の新しい veth インスタンス）、
VPP は削除済みインスタンスに束縛されたままになります。
適用は成功を返し続け、ホスト netdev は up ですが、
フレームは一切動かず、`bpftool net list` には現在の
veth 上に XDP プログラムがありません（第4弾）。
`changed=0` の Ansible 再実行は VPP を再起動せず、これを
回復しません。したがって、ラボの撤去・再作成の後は
トラフィック脚の前に VPP を再起動し、適用前に
`bpftool net list` で `p6-lan1`／`p6-wan-a`／`p6-wan-b`
に driver XDP プログラムがあることを確認してください。
パッチ160（発見事項 F23、本人決定2026-12-21：検知のみ）
以降は agent 自身も検知します。AF-XDP プレーンの毎 apply
で、何も投入する前に列挙 netdev の XDP プログラムを
`ip -details link show dev <name>` で確認し、無ければ
名前付きで失敗し何も適用しません。回復はしません。
上記のとおり VPP を再起動してください。第19弾確認脚は
PASS しました（2026-12-21）：稼働中 VPP 下で p6-wan-a を
再作成すると apply が名前付きで失敗し何も適用されず
（健康形 `prog/xdp xdp_dispatcher`、tag 捕捉済み）、VPP
再起動後にプログラムが再付着して交通が復旧しました
——その再起動直後の初回 apply は古い API ソケットで
失敗しました（発見事項 F51、パッチ165でコード修正済み）。
第20弾（2026-12-22）の再起動脚は PARTIAL でした：F51 の
broken pipe は再現せず（初回 apply は再接続して CLI 実行
まで到達）、パッチ159の dump 照合が multilink ポリシーを
全再投入し watchdog restore は約52秒で収束しましたが、
初回 apply は F53 のインタフェース作成競合（lcp create
unknown input——API ソケットが startup config の AF-XDP
インタフェース作成より先に応答する）で502となり、交通も
F52 でブラックホールのままでした。F52・F53 はパッチ
167／168でコード修正済み。第21弾で、稼働中 agent 下の
VPP 再起動後の初回 apply 成功と交通復旧を再検証します。
第21弾結果（2026-12-22）：新規発見事項 F55 で PARTIAL
——F51/F53 機構は消え（再接続、インタフェース作成待ち
preflight、dump 照合再投入が全て動作）、watchdog
restore は約38秒で収束し交通も戻りましたが、初回 apply
（と診断再試行、2/2）は backend 固定10秒デバイス job
タイムアウトで HTTP 502 となり、configVersion が進まず
収束した apply が失敗として記録されました。F55 は
パッチ171でコード修正済み（原典 jobTimeout 180秒／
directMessageTimeout 15秒、呼び出し箇所毎に分類）。
第22弾で初回 apply 成功と version 前進を再検証します。
第22弾結果（2026-12-23）：新規発見事項 F56 で PARTIAL
——F51/F53/F55 機構の消滅を確認（初回 apply は36.0秒で
名前付き応答、10秒タイムアウトなし。preflight 待ち・
インタフェース出現・dump 照合再投入が動作）しましたが、
F44 linux-cp 読み戻し（FRR 適用後も静的経路が VPP FIB
に無い）で HTTP 502・configVersion 不変でした。その
apply が transport を解放した後に開始した watchdog
restore と2回目 apply は共に即収束し交通復旧（iperf
294 Mbit/s、ping 双方向5/5）。F56 はパッチ175でコード
修正済み（読み戻し中の不足経路の同一 apply 内 FRR
再投入）。第23弾で初回 apply 成功と version 前進を
再検証します。
第23弾結果（2026-12-23）：PARTIAL、F56 継続——
パッチ175の同一 apply 内再投入が2回とも発火
（journal attempt 1/2・2/2）しても静的経路は VPP
FIB に載らず（35.8秒で HTTP 502、configVersion
不変）、後の apply は200で交通も復旧しました
（iperf 約286 Mbit/s）。根本原因は証明済みです：
apply 冒頭の `lcp lcp-sync on` 再投入が linux-cp
pair の存在前に走り、pair 作成だけでは VPP
インタフェースのアドレスが tap へ同期されない
ため、tap に connected 経路が無くインタフェース
束縛の静的経路が不活性のままでした。パッチ177で
コード修正済み（pair 作成後の2回目 `lcp-sync`
再投入）。第24弾で初回 apply 成功・version 前進・
watchdog restore 不要を再検証します。
第24弾結果（2026-12-24）：PASS——VPP 再起動直後の
初回 apply は5.1秒で HTTP 200、configVersion
773→774、パッチ175の再投入保険は不発、静的経路は
`lcp-rt-dynamic` で VPP FIB に掲載されました。
gateway6 なし形状です（gateway6 形状は F60 で
apply 自体が通りませんでした）。F56 は実機解消
確認済みで、閉じた親はなく未決親21件不変です。
自己回復は決定により未実装のままです。順序規則を
飛ばした実行がデータプレーンについて何も証明しないことは
変わりません。

**インタフェース名解決の事前確認。** 管理設定は登録済み PCI
`dev_id` を参照し、agent はプレースホルダ名の上に永続化
された name book（agent 状態ディレクトリ
`/var/lib/reflexion-agent` の `name-book.json`）で名前へ解決
します。本版の初回適用前に、適用プラン／agent ジャーナルから、
名前がラボインタフェースへ解決されることを確認してください
（カーネルプレーンでは `p6-lan1` 等、VPP プレーンでは AF_XDP
アタッチに対して `vppctl show interface` が報告する VPP
インタフェース名）。代わりにプレースホルダ名（`pci-0000-…`）
が現れる場合は、ラボ手順としてレコードを投入します——agent
停止、既存 `name-book.json` のバックアップ、フロントエンド
から得た実 `dev_id` で
`{"records": {"<lan-dev-id>": "p6-lan1", "<wan-a-dev-id>": "p6-wan-a", "<wan-b-dev-id>": "p6-wan-b"}, "indexes": {}}`
を書き、再起動——そして投入が必要だったことを記録します。
name book の投入経路自体が、このような実行で確認されるまで
未検証であり、「投入が必要だった」は隠す手順ではなく所見
です。解決が無投入で働く場合は、その旨を記録して投入しないで
ください。パッチ93（発見事項 F11）以降、文書化した投入経路は
agent ユニット環境の
`REFLEXION_INTERFACE_MAP=<lan-dev-id>=p6-lan1,<wan-a-dev-id>=p6-wan-a,<wan-b-dev-id>=p6-wan-b`
で、起動時に手動レコードとしてシードされます。インベントリ
自動シードは既存レコードを上書きしないため、実 NIC が
カーネル可視でもラボのマッピングは壊れません。**注意
（第20弾のラボ側設定誤り）：** マップの値はプレーン毎に
異なります——kernel プレーンではホスト netdev 名
（p6-lan1／p6-wan-a／p6-wan-b）、AF-XDP プレーンでは VPP
インタフェース名（p6-lan1/0、p6-wan-a/1、p6-wan-b/2）。
AF-XDP 用 drop-in にホスト名を書くと全 apply が502
（lcp create p6-wan-a … unknown input）になります。これは
製品の発見事項ではなくラボ設定誤りです。各プレーンブロック
の初回 apply 前に、名前形式を vppctl show interface と
照合してください。

### 12.4 CPU 指針（4 vCPU）

- **VPP インスタンスは常に1つ。** 本版は第2の VPP を決して
  実行しません（対向は素の Linux）。それが 4 vCPU で成立する
  理由です。機能脚では playbook の CPU 形状（`vpp_main_core: 0`、
  `vpp_workers` 空＝メインコアのみ）を保ちます。ワーカー追加
  （`vpp_workers: "1"`）は P6-10 観測専用で、トラフィックを
  生成する namespace を飢餓させるため、その数値がここで
  ML-04 を閉じられないもう一つの理由になります。
- カーネルプレーン脚は軽量です：転送、namespace、トラ
  フィック生成器がポーリングスレッド無しに 4 vCPU を共有
  します。iperf3 は、数百 Mbit/s を超える設定キャップより
  先に CPU で飽和すると見込んでください。QoS キャップ
  （P6-07/P6-12）は観測された無整形レートより十分低く設定
  しないと、キャップテストはポリサではなく VM を測ります。
- backend、agent、frontend は従来どおり VM を共有します。
  計時脚の最中に BE-05 負荷ハーネスやパッケージビルドを
  走らせないでください。

### 12.5 テスト毎の対応（P6-01〜P6-22）

分類：**そのまま**（手順不変）、**適応**（同じテスト、媒体を
明記のとおり変更）、**ハードウェア**（閉じるには実ハード
ウェアか第2 VM が依然必要。単一 VM 版の実行で観測を記録する
ことは可能）。

| テスト | 分類 | 本版での適応／基準の意味 |
|---|---|---|
| P6-01 構築 | 適応 | `phase6-netns.sh setup` が client/edge2 VM 構築を置換。登録デバイスは1台、対向は素の Linux（12.2）。ベースライン ping は `p6-client1` から。冪等性の脚：`setup` 再実行で重複なし。プレーン選択収束サブ項目 P6-01b/c/d は VM 切替に伴いここで合格可能。P6-01a（FRR+DPDK 選択）は切替前に記録する導入状態。 |
| P6-02 DPDK PMD | そのまま | P6-02a をプレーン切替前に VM の virtio NIC で実行。対向不要。バインド／再起動基準は不変。P6-02b（物理 NIC）はハードウェアに残る。 |
| P6-03 転送/NAT/firewall | 適応 | **両形式とも必須サブ項目**：veth 上 kernel（P6-03c）**と** veth 上 VPP-af-xdp（P6-03b）。従来の「（または VPP-af-xdp）」は一方の合格を両方の代わりにできた。対向 namespace が遠側で、そこの tcpdump が NAT 送信元書き換えを証明。iperf3 レートは機能証拠のみ。DPDK 形式（P6-03a）：ハードウェア。cradle 形式（P6-03d）も同様に適応（veth 上 zebra-rs+cradle）。 |
| P6-04 IPv6 転送 | 適応 | P6-03 と同様に `fd00:50::/64` → `fd00:60::/64`。 |
| P6-05 トンネル | 適応 | トンネルは `p6-edge2` の素の Linux で終端（カーネル VXLAN/GRE または IPsec）。線形式 tcpdump は DPDK と違いホスト veth 端で可能。P6-05b/c/d/e はここで合格可能。P6-05a（DPDK）はハードウェア、P6-05f（両端管理、ED-02a.5）は本版では合格不可。 |
| P6-06 LAN-NAT 1:1 | 適応、条件付き | P6-06b は VPP プレーン必須：veth 上の `vpp-af-xdp`。ピン版数ビルドで veth 上 AF_XDP が失敗する場合は本版では blocked。P6-06c（kernel nft）と P6-06d（cradle）は本版に固有。P6-06a（DPDK）はハードウェア。 |
| P6-07 VPP QoS 部分集合 | 適応、条件付き | P6-07b は P6-06b と同様。P6-07c/d（tc HTB）は固有。P6-07a（DPDK）はハードウェア。ポリサキャップは観測された無整形 veth レートより低く（12.4）設定しないと脚は VM を測る。 |
| P6-08 multilink 転送 | 適応、条件付き | `p6-wan-a`/`p6-wan-b` 上の VPP-af-xdp（P6-08b）。カウンタと egress がポリシーに従う基準は不変。負荷分散の分割は機能証拠のみ。kernel 形式 P6-08c も同様に適応。逆方向独立性（P6-08e／ML-01c）は対向が素のルーティングのためここでは合格不可で、P6-08a（DPDK）はハードウェア。 |
| P6-09 フェイルオーバ/品質 | 適応 | キャリアダウン＝`carrier wan-a down`。品質再選択は `netem wan-a delay400`——劣化 VM 待ちで**blocked ではなくなります**。P6-09b（AF-XDP）と P6-09c（kernel）はここで合格可能。P6-09a（DPDK）はハードウェア。中断時間は意味を持ちます。IPv6 とポリシー毎オーバーライド脚は各サブ項目内で記載どおり。 |
| P6-10 スループット/Mutex | ハードウェア | 観測は記録可能だが、veth/CPU の律速が先に来る。ML-04 は単一 VM 版の数値では閉じない。 |
| P6-11 FRR ライブ | 適応 | edge1 の FRR、`p6-edge2` の対向 FRR で OSPF/BGP 隣接。読み戻しと名前プレフィックス脚は不変。P6-11a（カーネル FIB）と P6-11d はここで合格可能。linux-cp で VPP へ入る脚は af-xdp プレーンでのみ P6-11b を合格させ（P6-06 と同様に条件付き）、P6-11c（DPDK 接続）はハードウェアに残る。カーネル FIB 脚単独の合格は ED-02d も ED-14 も閉じない。 |
| P6-12 カーネルプレーン | 適応 | 本版に固有：veth 上の P6-12a〜f（トンネル/NAT/nft/tc HTB/`ip rule` 操舵/IPv6/LAN-NAT/品質）。再操舵は `carrier` で計時。P6-12g（cradle 繰り返し）も veth 上で同様に適応。手順はそれ以外記載どおり。 |
| P6-13 strongSwan IKEv2 | 適応 | `p6-edge2` の対向 strongSwan。ESP tcpdump はホスト veth 端。P6-13a/b/c はここで合格可能。VPP ikev2 脚 P6-13e は P6-06b と同様に条件付き。P6-13d（DPDK）はハードウェア。 |
| P6-14 zebra-rs apt | そのまま | P6-14a と P6-14b を VM 自体で、先にスナップショット。対向不要。 |
| P6-15 zebra-rs 読み戻し | 適応 | edge1 の zebra-rs、`p6-edge2` の対向デーモン。読み戻し／注記／BGP 表面脚は不変。P6-15a（kernel）、P6-15b（AF-XDP、P6-06b と同様に条件付き）、P6-15d（cradle）、P6-15e はここで合格可能。P6-15c（DPDK）はハードウェア。AG-09 は依然表面のみ。 |
| P6-16 VPP トレース | 適応、条件付き | P6-16a トレース手順を veth トラフィックのある af-xdp VPP で。P6-16b（DPDK）はハードウェア。依然表面採取のみで AG-09 は閉じない。 |
| P6-17 Docker アドオン | そのまま | VM 上の Docker。機能スモークは `p6-client1` の LAN アドレスへ到達。 |
| P6-18 ntopng アドオン | 適応 | P6-18a ホスト常駐形式は記載どおり。tap は `p6-lan1` セグメントを観測。P6-18b backend 半分のブロッカーは不変。 |
| P6-19 アップグレード訓練 | そのまま | VM 上で。ping 中断は `p6-client1` から測定。 |
| P6-20 Ansible 実走 | 適応、条件付き | 新規 VM 無し：可能なら systemd コンテナで、無ければスナップショットを挟んで本 VM 上で逐次実行。systemd の無いコンテナはユニット挙動を証明できない——どちらの形式で実行したか記録し、逐次／コンテナ形式しか可能でなかった場合、P6-20a/b/c は部分証拠として記録し、新規ホストの側面でサブ項目は開いたまま。 |
| P6-22 ハイブリッドプレーン（ED-18a） | 適応、条件付き | P6-22b（証拠監査）はどこでもそのまま。P6-22a/c/d 機構脚は、WAN を veth af-packet netdev（`edge_af_packet_wan_interfaces: [p6-wan-a]`、名前簿／インタフェースマップ種付けは12.3節）とし、LAN 側を VM の virtio NIC の DPDK 束縛としてここで実行可能——veth ホスト端は DPDK LAN になれないため、そのトポロジを組めなければ本版では脚は **blocked** と記録し、カーネルプレーン合格へ変換しません。シェーピング上限は観測した未シェーピング veth レートより低く設定（12.4）。ここでの合格は netns 媒体を記録して ED-18a.3/a.4 を合格させ、ED-02 脚は合格させません。P6-22e はハードウェアです。本版の数値は観測で、ED-18a.5 を合格させず D9 も決着しません。 |
| P6-21 Edge teardown | そのまま | VM 上で、最後に、先にスナップショット。namespace ラボも撤去し両方記録。P6-21a/P6-21b のどちらを合格させるかは撤去した導入形式次第で、他方は残る。 |

### 12.6 単一 VM 版結果の記録

実行ヘッダに単一 VM 版である旨を記して第9節テンプレートを
サブ項目毎1行で使い、登録簿への効果はサブ項目粒度で書きます。
例：「ED-02a.1 合格（単一 VM netns 版）。ED-02 は a.2〜a.5 で
開いたまま」「ML-01a が veth 上 vpp-af-xdp で合格。ML-01 は
ML-01b（DPDK）と ML-01c（両端）で開いたまま。性能は
ML-04a／ハードウェアに残存」「P6-09b 品質再選択が netem で
blocked 解除され合格。P6-09a は残存」。パッチ83以前の例
（「ML-01 の……を veth 上 vpp-af-xdp でクローズ」）は、まさに
クローズ規律が禁じる単一変種クローズです。単一 VM 版の合格が
スループット、PMD、ベアメタルの主張を格上げすることは決して
なく、互換マトリクスの検証境界の文言は主張に媒体を付けたままに
しなければならず（「ハードウェアで検証済み」ではなく「単一 VM 内
veth 上で検証済み」）、動かすのは合格したサブ項目のマトリクス
セルだけです。
