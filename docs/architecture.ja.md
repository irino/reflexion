# reflexion アーキテクチャ（外部設計）

この文書はシステムをその境界から見た姿を記述します。
コンポーネント、それらの間の契約、その契約が運ぶモデルです。
コンポーネント内部は `internal-design.md` にあります。契約の
決定が調査に由来する箇所では、その記録を引用します。記録は
`docs/` 配下にあり、それが根拠で、この文書が仕様です。

```
                Northbound REST API (golden master)
  browser / desktop ─────────────►┌──────────────┐
  (frontend, Dioxus)              │   backend    │ PostgreSQL + JSONB
                                  │              │ or embedded SQLite
  edge agent ── register (HTTPS)─►│  device API  │
  edge agent ══ device channel ══►│  (WSS jobs)  │
                (WebSocket)       └──────────────┘
                     │
              sync-device request sets
                     ▼
  ┌─────────────────────────────────────────────────┐
  │ agent: translator ─► EdgePlan ─► sync engine    │
  │        ─► PlanTarget ─► control plane (FRR /    │
  │        zebra-rs) ─► kernel FIB ─► linux-cp ─►   │
  │        VPP (DPDK / AF_XDP)   or: kernel FIB     │
  │        forwards directly, or cradle-rs (eBPF)   │
  │        multilink: ml-core ◄─► reflexion-fwabf   │
  │        VPP plugin (VPP data planes only)        │
  └─────────────────────────────────────────────────┘
```

## 1. コンポーネントと契約

| コンポーネント | 提供する契約 | 消費する契約 |
|---|---|---|
| backend | Northbound API（ゴールデンマスター）、デバイス API（登録 + チャネル） | ストア（PostgreSQL/SQLite）、確認メール用 SMTP |
| frontend | 運用者 UI | `api-client` crate 経由で Northbound API |
| api-client | Northbound API への型付き Rust アクセス | ゴールデンマスターの形状 |
| agent | エッジホストをバックエンドのリクエストセットへ収束させる、統計を報告する | デバイス API、データプレーンの表面（VPP CLI／バイナリ API、vtysh、`vtyctl`、ホストコマンド） |
| ml-core | multilink の判定: ACL/FIB の結果と品質入力を与えると、パケットごとの判定と制御テーブルを返す | なし（純粋、VPP 非依存） |
| vpp-plugin-multilink | `reflexion-fwabf` feature ノード、fwabf 互換の CLI とバイナリ API | VPP（26.06 / 27.02）、acl プラグイン、`ml-core` |
| Edge Ansible | Ubuntu 26.04 上の起動順序付きエッジホスト | VPP / FRR / zebra-rs のパッケージ配置、エージェントのバイナリ |

## 2. Northbound API とゴールデンマスター

管理 API の契約は単一の OpenAPI 文書、**ゴールデンマスター**
（`reference/golden-master.yaml`）です。**155操作、100パス、
171スキーマ**、版数文字列は `6.5.1-reflexion.1`。aikonlee
fork の OpenAPI（v6.5.1、コミット `0fc7616`）から導出しま
した — fork が上流 v6.3.37 の完全な上位互換であるため選んだ
ものです — そのうえで、両方の実バックエンドの *実測* 挙動に
対して項目ごとに修正しました。これはどちらかのバックエンド
文書の写しではなく契約です。両者が食い違う箇所では fork の
挙動を正とし、両文書とも自らのコードと違う箇所ではコードが
勝ちました。

互換性は主張ではなく強制されます。

- バックエンドの契約テスト（`backend/tests/contract.rs`）が
  ゴールデンマスターの形状に対して操作を検証する。
- API クライアントのモデルテストが、運ぶ型のワイヤ形状を
  正確に固定し、仕様のずれがテスト失敗として現れる。
- フロントエンドは *Node* バックエンドに対して先に作られた
  基準クライアントであり、Rust バックエンドは、Rust バック
  エンドを見たことのないクライアントを満たさなければなら
  なかった。

実測した21項目の差分がどう解消されたかは
`docs/golden-master-decisions.md` に、元の実測は
`docs/golden-master-diffs.md` に記録されています。土台
を選んだ fork と上流の比較は
`docs/aikonlee-vs-upstream-diff.md` です。

### 2.1 認証（実測、上流では一部未文書化）

- ログインは `{username, password}` で
  `POST /api/users/login`。上流の OpenAPI はこの操作を全く
  記述していません。
- JWT は **`Refresh-JWT` レスポンスヘッダ** で返ります。
  ボディは `{name, status}` のみ。後のレスポンスが同じ
  ヘッダでローテーションしたトークンを運ぶことがあり、
  **空** のヘッダ値は「ローテーションなし」を意味し、無視
  しなければなりません（採用するとセッションが消えます）。
- 認証付きリクエストは `Authorization: Bearer <jwt>` を
  使います。`APIKEY` ヘッダ単独ではユーザエンドポイントの
  認証になり **ません**（401、実測）— OpenAPI のセキュリ
  ティスキームが OR を示唆しているにもかかわらずです。
- 登録は `POST /api/users/register` で、続いてメール確認
  （`POST /api/users/verify-account`）。登録時の拠点数は
  ワイヤ上 `numberSites` で運ばれます（fork のルートが自らの
  `numSites` モデル項目へ写像する）。バックエンドは旧名も
  受け付けます。
- 成功した DELETE は空ボディで答えることがあります。

実測の記録は `docs/auth-verification.md` です。

## 3. デバイスプロトコル（バックエンド ⇄ エージェント）

デバイス向け契約は原典 flexiEdge プロトコルで、両側とも
再実装しています。

**登録。** エージェントは組織の登録トークン、マシン id／名前、
エージェント（プロトコル）版数、インタフェース一覧を
`POST /api/connect/register` へ送ります。インタフェースの
`devId` はサーバ側で検証され（PCI / USB / VLAN 形式）、
対応しないものは除かれ、1つも残らなければ登録は失敗します。
応答はデバイストークンと接続先ブローカー（`server`）を
運びます。エージェントは自身の版数として、実装している
*プロトコル* 版数（6.5.1）を提示します。バックエンドは登録
とチャネルのハンドシェイクをその版数のメジャーでゲートする
ためです。

**チャネル。** `wss://<broker>/<machineId>?token=<deviceToken>`
への素の WebSocket（socket.io なし）で、`User-Agent:
<name>/<version>` と、ブローカー自身の origin に設定した
`Origin` ヘッダを付けます — Node バックエンドのハンド
シェイクは origin を確認し、無いとアップグレード済み
ソケットを紛らわしい 401 で閉じます。受け入れられるのは
登録済み *かつ承認済み* のデバイスだけです。バックエンドは
WebSocket の ping/pong でチャネルを保ち、統計をポーリング
します。統計がプッシュされることはありません。

**フレーム。** JSON エンベロープ `{seq, hostId, msg, jobid}`。
`seq` は不透明な文字列（原典では `"<counter>:<random8>"`）で
verbatim に echo されます。リクエストは `{entity, message,
params}` オブジェクトで、レスポンスは成功時
`msg = {"ok": 1, ...}`、失敗時 `ok: 0` を運びます — 整数で、
ジョブブローカーは厳密に比較します。エージェントが答える
動詞には次が含まれます。

- `sync-device` — 設定ジョブ。`params` が **リクエスト
  セット**（§4）と任意の full-sync 指示を持つ。
- `get-device-stats` — `ok`、`period`、`utc` を運ぶ統計
  エントリで答える。
- `get-router-stats` — パス選択（multilink）統計を原典
  エージェントの形状で答える。

**圧縮。** エージェントのレスポンスは原典エージェントの
形式を使います。レスポンスボディ全体を zlib 圧縮して
base64 化し、フレームは `"compressed": 1` を運び、エンコード
後のボディが **8192文字** を超えると `chunk` / `lastChunk`
フレームに分割します。形式は原典 `fwagent` と同じく一方向
（エージェント → バックエンド）です。

## 4. sync モデル

設定は **リクエストセット** として流れます。原典バック
エンドの deviceLogic 語彙（`add-interface`、`add-tunnel`、
`add-route`、`add-multilink-policy` など）での
`{entity, message, params}` 動詞の配列です。デバイスに対する
バックエンドの望ましい状態 *そのもの* がそのリクエスト
セットであり、エージェントは最後に適用したセットを適用済み
状態として永続化します（`applied.json`: リクエスト、それが
生成したプラン、failed フラグ、multilink レジストリ）。

sync エンジンは 望ましい状態 → 適用済み状態 へ収束させます。

- **diff（smart sync）:** エンティティごとに、変わらない
  リクエストエントリは読み飛ばし、変わったものは再適用、
  無くなったものは撤回します。差分のためにデータプレーンは
  再起動しません。
- **full sync:** プラン全体を適用します。契機は、明示の
  `full-sync` ジョブ、初回 sync、failed な適用済み状態、
  制御プレーン／データプレーンの変更、そしてエスカレー
  ションです。
- **失敗のはしご:** 失敗した差分は、前のプランを全体に
  再適用してロールバックします。ロールバックも失敗した
  場合にだけ、望ましいセットの full sync へエスカレーション
  し、状態を failed とマークして次の sync も full にします。

これが従う設計 — 原典エージェントのコードから実測した
smart sync + full sync フォールバック — は
`docs/edge/phase5/phase5-design.md` の §11 です。

## 5. エッジプランのモデル

変換と適用は **プラン** で分離されます。sync エンジンの
変換層がリクエストセットを `EdgePlan`（決定的で副作用のない
値）にし、`PlanTarget` がプランを具体的なデータプレーンへ
適用します。プランが2つの半分の間の契約であり、
`reflexion-agent plan` が表示するものです。

プランのセクション:

| セクション | 内容 |
|---|---|
| `plane`、`dataplane` | プランが対象とする制御／データプレーン |
| `vpp_cli` | VPP CLI コマンド、適用順 — データプレーンの構成物のみ（インタフェース、トンネル、NAT、ACL） |
| `vpp_api` | 原典エージェントが VPP バイナリ API で行う操作（ACL プラグイン、NAT44）、テキスト形式 |
| `frr_config` | ルーティングデーモン設定、FRR テキスト形式 |
| `routing_yaml` | 同じルーティング設定の zebra-rs YAML 形式 |
| `system_config` | zebra-rs のシステムレベル YAML（cradle 有効化） |
| `host_config` | ホストサービス設定、そのネイティブ構文で（DHCP） |
| `host_commands` | カーネル系プレーン向けホストコマンド（`ip`、`nft`、`ip xfrm`） |
| `notes` | 運用者／適用側が知るべき決定（先送りした構成物、このプレーンで非対応の機能） |
| `default_routes` | WAN デフォルト経路候補集合（gateway／gateway6、学習・運用者デフォルトと metric。第7節） |

モデルを定義する規則は2つです。

- **非デフォルト経路はエージェントが VPP に直接書かない。**
  ルーティングデーモンに設定し、デーモンがカーネル FIB に
  入れ、VPP プレーンでは linux-cp がカーネル FIB を VPP に
  写します。原典 flexiEdge でも同じ役割を fork 版 VPP の
  VPPSB tap-inject が担っていました（記録:
  `docs/edge/phase5/phase5-frr-vpp-sync-findings.md`）。
  唯一の例外は WAN デフォルト経路候補集合（F60）です。
  導出デフォルトを FRR 静的経路として描くとホスト
  RA／DHCP のカーネル既定経路に負けて VPP FIB に載らない
  ため、候補は agent 自身の FIB source で転送 FIB へ
  直接投入します（kernel は転送用 table 199、cradle は
  zebra-rs 勝利グループ metric）。ホスト管理デフォルト
  経路は奪いません。overlay の変化（carrier、monitor
  判定、学習 gateway）はリクエストセットの diff では
  なく、ターゲットロック下の専用 runtime 再収束経路で
  反映し、carrier は linux-cp tap ではなく物理
  netdev から読みます（F61／F65、第26〜第27弾で
  PASS。cradle 冷状態 IPv6 は第28弾でも F68
  継続で FAILしました。tc flower punt は cradle
  の tcx ingress attach の後ろにあり NS に届き
  ません——一致条件ではなく順序の問題で、
  bpftool により第29弾で確定しました（第33弾：脚1 F74 PARTIAL、transit中核は実機成立——SVI echo・client1⇔client2 transit IPv4／IPv6双方向全て5/5（撤回・再apply後も）、iperf約338／296 Mbit/s sender SUM、WAN-A L3 hopでTTL／hlim減衰、パッチ214 datapath実効はtransit中核について証明済み——も、LAN ARP request 1件・NS 1件がもう一方のbridgeメンバー（wan-b）へfloodし「LAN ARP／NS漏れなし」条件未達。脚2 MLD PARTIAL／未証明、広窓（join・query注入・遅延待ち）でもkernel生成report捕捉なし、crafted reportはLAN捕捉・WAN放出なしの補充のみ。脚3 RA PARTIAL／未証明、形状内にRA daemon不在、RSはLAN捕捉・RA応答なし・WAN放出なし。脚4直接deb未実施、apt候補がピンと一致しフォールバック経路を通っていない。脚5 F75 VLANは制限記録のみで再検証脚なし。VM cleanup完了configVersion 1129。漏れコピーはpunt後kernel bridge floodingと判定（確定に近い。cradle XDPはplain bridge BUMをfloodせずピン留め逆アセンブルで確定、TC l2_switchへはpuntのTCX_PASSがtcx chainを終了させるため到達しない）。BUMを全メンバーへfloodするのはVPP bridge domain・cradle L2_MEMBERS・kernel bridge三面共通のswitch意味論であり、漏れなし条件はswitch意味論では原理的に満たせず、メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（datapath変更なし）。第33弾のホスト発BUM非漏れ1件は第34弾で再現せず、ホスト発BUMは両メンバーへ到達しました。F75は制限明記のみで修正未着手、VLAN本実装時判断））。
- **未知の動詞は変換全体を失敗させる。** 設定の半分を黙って
  適用する方が、何も適用しないより悪い。

インタフェース名は変換 *前* に、ターゲット経由で解決します
（そのインタフェースダンプとエージェント自身の記録）。VPP
インタフェース名はマシンの PCI トポロジに依存し、変換時には
知り得ないためです。

## 6. プレーン選択の対応表

制御プレーン（ルーティング設定の所有者）× データプレーン
（転送者）:

|  | kernel | cradle | VPP+AF_XDP | VPP+DPDK |
|---|---|---|---|---|
| **FRR** | ✓ | — | ✓ | ✓（既定） |
| **zebra-rs** | ✓ | ✓ | ✓ | ✓ |

- `cradle` は zebra-rs 制御プレーンを必要とします（zebra-rs
  が cradle エンジンを起動・監督し、自らの経路を流し込む）。
- `kernel` ではプランの VPP セクションは空のままです。
  インタフェースとトンネルはホストコマンドになり（ネイティブ
  VXLAN、PSK トンネルは GRE + xfrm）、NAT とファイアウォール
  は nftables テーブルになります。
- `cradle` では経路は zebra-rs 自身からエンジンに届き、
  エージェントのプランはシステムレベルの有効化を運びます。
- 2つの VPP プレーンの違いは VPP が NIC に接続する方法だけ
  です（DPDK ポーリングモードドライバか AF_XDP ソケット）。
  プランは同一です。
- **multilink の完全な形は VPP の機能です**（§7）。
  kernel プレーンでは同じポリシーが経路レベルの形を取り
  ます（ml-core の適格性を共用し、agent 専有の `ip rule`
  とテーブルで駆動 — 設計 12.3）。cradle では multilink
  に等価物がなく、`notes` に報告されます。QoS はそれらの
  プレーンではホストの `tc`（HTB）コマンドとして描画
  されます（設計 12.3）。
- プレーン／データプレーンの選択変更は full sync を強制
  します。

プレーンごとの性能の見通しは
`docs/edge/phase5/phase5-dataplane-performance.md` に、
選択の枠組みとなった比較は
`docs/edge/phase5/phase5-dataplane-comparison.md` に
集められています。

第35弾（2026-12-27、cradle完成脚）は全脚実施しました：A2 IPv6 PASS、B1 multilink中核 PASS、B2 quality PASS、B3 carrier PASS、B5 ECMP PASS。A1 NAT／firewall FAIL（F76）、A4 LAN-NAT FAIL（F76）、A3 tunnel FAIL（F77）、A7 IKEv2 FAIL（F78）、A5 QoS FAIL（F79：HTB上限は実効、DSCPマーキングと逆向きpolicer区別なし）、A6 PARTIAL、B4 IPv6 multilink PARTIAL（priority脚はラボpeerアドレス喪失で未証明）、B6 tunnel egress blocked（前提A3 FAIL）、B7 PARTIAL／BGPはFAIL（F80：zebra-rs文書拒否）、B8 blocked。開示noteは全applyで不在でした（F81）。VM cleanup完了、configVersion 1270。閉鎖主張なし（ED-02a.4／b.4、ED-08、ED-02f.4、ED-04d、AG-09bはいずれも全脚合格ではありません）、未決親21件不変。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。

第36弾（2026-12-27、F76〜F78橋渡しpuntプローブ。プローブ弾であり、手作業成立は方式証明までで製品合格ではありません）は全脚実施しました：脚0ガード・F81成立（masquerade単独は開示noteが実態一致でapply成功、firewall deny／LAN-NAT／tunnel／IKEv2はいずれもHTTP 502で形状名指し拒否、configVersion不変、部分適用なし、DIA維持）。F76は部分成立で橋渡し中核が成立しました（routed port宛IPv4をcradle_tcより前の手作業tcx puntでkernelへ渡すとmasqueradeとLAN-NATが双方向成立し、fragment／ICMP error、priority／swap steering、bridge回帰も成立、関係捕捉に平文・未変換egressなし）が、firewall denyは製品描画形では不成立でした：fwd VRF配下ではnftables forward hookのINが物理ingress名でなくfwdになるため、iifname描画の是正が必須です（F76副機構、新規番号なし）。load-balancingは分散しませんでした（kernel tableの単一nexthop、egressはWAN-B単独。未成立として開示）。punt併用でDSCPマーキングはワイヤに出ましたが（EF）逆向きpolicer区別は依然なく（F79残件）、HTB上限は実効のままでした。遷移漏れ窓の定量は未実施です（開示）。F77は不成立でした：tunnel decapはXDP段（cradle_xdp）で消費されTC puntに届かず、enslavement／静的neigh／port化／GREの各形とも交通不成立でした。F78は部分成立でした：charonをfwd VRFで起動するとSAが確立し再起動後も再確立しましたが、内側交通は不成立（F77依存）でpeer-origin initiateも未成立でした。fail-closedは保持され平文egressはありませんでした。新規欠陥なし。VM cleanup完了、configVersion 1388、全インタフェース未割当、AF-XDP復帰、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していません。同時進行の本実装（別担当）ではF76 punt拡張A（routed port宛IPv4をreflexion_puntでkernelへpuntし、nftables forward／input／classifyのiifnameをfwd VRF下でも効く形へ是正）を製品コードへ入れますが、ガード解除は本実装＋再検証合格後で、本パッチ群では解除しません。tunnel／IKEv2ガードは維持します。F77／F78はDプローブ（routed portのeBPF無効化）か制限正式化かの次段判断として残し、ここでは決めません。
第37弾（2026-12-27、F76 punt再検証。ガード一時解除は検証ビルドのみで、製品ビルドのガードは維持）は全脚実施しました：脚0ガードPASS（deny outbound／inbound、port-forward、LAN-NAT、tunnel none、IKEv2 PSKはいずれもHTTP 502で形状名指し拒否、configVersion不変、DIA維持）。脚1 masquerade PASS。脚2 punt直接証明PASS（tcx順序reflexion_punt→cradle_tc、routed_macs、run_cnt増加）。脚3 QoS PASS（HTB上限実効、DSCP EFがワイヤ到達。逆向きpolicer区別が出現しましたが記録のみで、F79の格上げはしません）。脚4 steeringはラボ形状補充後にPASS（priority／swap）、load-balancingは単一egressのみで開示残件です。脚5 bridge PASS。脚6遷移・再起動PASS。脚7遷移漏れ窓は漏れありで合格主張なし（合計1,044件、10クラスタ、各約0.19〜0.24秒、全件未変換、定常時denyは実効、機構未確定）。脚8a deny PASS、8b LAN-NAT 1:1 PASS、8c inbound deny-all PASS、8d port-forward FAIL（新規F82）、8e deny＋LAN-NAT併用PASS。F82は、backend syncgenが`classification.destination.ipProtoPort`の中身を`destination`直下へ平坦化する一方、agentは`destination.ipProtoPort.interface`を読むため、保存形状のport-forward（および同型のnat1to1）が全プレーンで常にapply失敗する欠陥です。パッチ225で修正済み、実機再検証待ちで、合格主張はしません。VM cleanup完了、configVersion 1482、全インタフェース未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除しません（deny／LAN-NAT／tunnel／IKEv2維持）。遷移漏れ窓の機構切り分けとガード解除判断は次段です。
第38弾（2026-12-28、F82実機再検証、遷移漏れ窓の機構確定、F83）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；cradle（検証ビルド、deny/LAN-NATガードのみ解除）はport-forward PASS、nat1to1 PASSで未変換LAN送信元はワイヤに出ず、edgeAccessはPARTIAL；kernelはport-forward PASS、nat1to1 PASS、edgeAccess PARTIAL；AF-XDPは3形状とも交通成立だがPARTIAL。F82は3プレーンとも実機解消した。edgeAccessは指定外WANで全プレーン素通し（ACLは指定interfaceにのみ付き、他WANにinboundポリシーが無い）で、番号付けせず意味論観測として記録する。inbound deny-allを全WANへ広げるかは本人判断で、ここでは決めない。脚2遷移漏れ窓は機構がnft側と確定し、合格主張なし（1,276件、12クラスタ、各約0.185〜0.242秒、全件未変換。クラスタ中もpunt run_cntは全量継続し、nftサンプラがテーブル不在・不完全を捕捉——rebuild_nftのflush→delete→逐次再投入の窓。定常時deny実効）。パッチ227で修正済み（単一の原子的なnft -f -トランザクション）、実機再定量待ち。新規F83：AF-XDP inbound ACL撤回が毎回502 acl_del retval -142 ACL_IN_USE_INBOUND（plan順撤回が適用中のまま削除し、オブジェクトが未適用で残留）。パッチ228で修正済み（detach先行）、実機再検証待ち。VM cleanup完了、configVersion 1613、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していない（deny/LAN-NAT/tunnel/IKEv2維持）。ガード解除とedgeAccess他WAN意味論は、第39弾再検証後の次段判断である。
第39弾（2026-12-28、漏れ窓再定量、AF-XDP ACL撤回、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；脚1漏れ窓再定量PASS（deny対象UDP 500pps＋masquerade 500pps、再構築12 applyで未変換漏れ0件、masq捕捉39,924件全件変換済み、LAN送信元0、nftサンプラ4,512件でテーブル不在0——パッチ227が実機で漏れ窓を閉じた）；脚2 AF-XDP ACL撤回は撤回PASS（port-forward／nat1to1／edgeAccessとも撤回apply全て200、ACL残留なし、撤回後交通拒否——F83実機解消。edgeAccess他WAN到達607 Mbit/sは同型の意味論観測として記録し判定に混ぜていない）、outbound policy全撤回も200・残留なしだがdeny執行自体が不成立のため脚全体はPARTIAL（新規F85）；脚3回帰PARTIAL（cradle検証ビルドのdeny／LAN-NAT／port-forward／nat1to1とkernel port-forward／nat1to1はPASSで未変換egressなし。bridgeは未割当状態から入る遷移でmember L2 v4・transit v4がブラックホール（新規F84）、multilink steering＋wanNatEnabled併用ではLAN送信元のまま未変換egressし応答が配送されず不成立（新規F86、wanNat offでは成立））；脚4 multilink rules→空遷移プローブはクリーン（apply 200、ml ACL残留なし、ping回復）。F84：cradle bridgeへWAN-B未割当（link DOWN）状態から入るとbridge memberにcradle_tc/cradle_egress/XDPが付着しmember L2 v4・transit v4がブラックホールになった（ARP解決、v6/SVI成立、apply 200）。割当状態から入ると成立し、zebra-rs再起動＋applyで回復——収束が遷移履歴依存。パッチ231で修正済み（bridge memberはebpf無効を明示描画）、実機再検証待ち。F85：VPP系outbound deny ACLが生成されるがLANへ適用されずdeny対象iperfが489 Mbit/sで成立した（fw-default-allowの後続適用がインタフェースのinput ACLリストを置換）。パッチ230で修正済み（インタフェース毎単一チェーンACL、inboundも同型）、実機再検証待ち。F86：AF-XDP multilink steering＋wanNatEnabled併用でsteered egressがLAN送信元のまま未変換で出て応答が配送されず不成立だった（apply 200、開示noteなし。steeredパケットがDPO impositionでNAT44 in2outより前にfeature arcを離れるため）。パッチ232で修正済み（NAT44 output-feature変換＋fwabf arc順序固定）、実機再検証待ち。ガード解除の材料は揃った（漏れ窓0件、F83実機解消、cradle検証ビルドでdeny/LAN-NAT/port-forward/nat1to1の定常執行と撤回が成立し未変換egressなし）が、ガードは解除していない：ガード解除とedgeAccess他WAN意味論は本人判断でここでは決めず、F84をその束に含めるかも同じ判断に含む。tunnel/IKEv2ガードは維持する。VM cleanup完了、configVersion 1775、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。
第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。
第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。
第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第46弾（2027-01-01、KVMラボ、パッチ248〜249到達・触れたファイルのblob一致をorigin/main afa84f4で確認。KVMラボであり従来VM第45弾本体の代替ではなく、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残ります）は脚0〜5を判定どおり格上げなしで実施しました。脚0 LAN-NAT単独（peer返信経路assert入り）PASS、F91解消を実機確認（apply→再apply→撤回→再apply全て200、identity mappingとloopback rx FIB forwarding、ping両方向5/5（mapped宛inbound含む）、iperf outbound約1.67Gbit/s・inbound約2.22Gbit/s、変換egress捕捉、LAN-src漏れ0。wanNat=falseと重ならないmapped prefixでも成立し、撤回後残留なし）。脚1 LAN-NAT＋multilink FAIL（priority/swapともapply 200、変換egressと返信をpeerで捕捉したがping 0/5・iperf双方向不達、返信がdst LAN宛のままWANへ再egressしてループ。切り分けプローブでmultilinkポリシー単独（wanNat=false、LAN-NATなし）でも再現し、F91でもF88でもありません。F88はmultilink＋wanNat形状の別観測として分離）。脚2 nat1to1回帰・重なり形状PARTIAL（nat1to1 wanNat有効でinbound/outbound ping 5/5・iperf成立、撤回挙動も正常でF90 identity抑制は壊れていません。重なり形状ではnat1 inboundは成立する一方、nat1 inbound ACLのdeny-all tailがLAN-NAT返信を落とす併用意味論の残件で、番号付けしません）。脚3 QoS policing区別・EF PASS（EFマーキングtos 0xb8をワイヤで観測、逆方向iperf 9.78Mbit/s（設定10Mbps近傍）でviolateカウンタ増加、順方向約1.60Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、policer_input -2再発なし、撤回後残留なし）。脚4 cradleガードPASS（tunnel VXLAN／IKEv2形状ともF77／F78のfail-closed名指し拒否、configVersion不変、平文・LAN-src egressなし。他5形状も全て名指し502。別観測として番号付けせず記録：cradle DIA applyがdestination空表示のIPv6 static routeで502、未割当IF残留XDPは合格条件外で継続）。脚5 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL・mapped FIB残留なし、AF-XDP復帰、管理経路無事、最終configVersion 72、秘密混入なし）。脚1の機構はF92と番号付けしました（製品欠陥、コードと失敗プローブで機構確定：multilinkのIF inventoryにWAN分類を記録する経路が無く、classify_interfaceの呼び出しが存在せず、lcp create／multilink link行の既定で全WANがLANと分類されたため、lan-rxポリシーがWAN ingressにもattachされ、分類prefixに一致する返信がWANへ再steeringされました。kernel形式の無制限to-prefix ip ruleも同型で、cradleのstatic route形式は同型ではありません）。パッチ250でplanの型付き物理IF記録から分類し、kernel steering ruleをingress IF毎に制限します。実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

## 7. multilink

multilink（flexiWAN の Path Selection）は分類したトラフィック
をラベル付きパス間に振り分けます。アーキテクチャは次の通り
です。

- **ラベルはエージェント側の名前で、データプレーンは u8 ID
  だけを見る。** エージェントのラベルレジストリが参照
  カウントと空きプール付きで 名前 → ID を割り当て、適用済み
  状態の中に永続化されるため、ID は再起動を越えて安定します。
- **リンク** は（ラベル集合, next hop, インタフェース）の
  三つ組でプラグインに設定され、**ポリシー** はグループの列
  です — 各グループは独自の選択順序（priority /
  load-balancing / link-quality）を持ち — ポリシー全体の
  fallback（by-destination か drop）とデフォルト経路の
  override ゲートを伴います。ポリシーはインタフェースに
  attach します。attach はアドレスファミリ毎で、IPv4
  プレフィックスのルールは IPv4 arc に、IPv6 プレフィックスの
  ルールは IPv6 arc に付きます（後者は原典が IPv4 のみのところを
  広げた reflexion 拡張です。ML-02）。
- **品質選択は閾値適格** です（score モードはありません）。
  ポリシーはサービスクラスのプロファイルを運び、リンクは
  平滑化した損失 / RTT / ジッタがプロファイルの上限以下に
  ある間だけ適格です。適格リンク間ではプロファイルの
  best-effort 指標が決め、適格が1本も無い場合はその指標で
  最良のリンクをそのまま使います。適格の反転は3回連続の
  評価の後だけです（ヒステリシス）。既定プロファイルは
  ITU-T G.1010 から導出され、プラグインの
  `fwabf quality-requirements` 表面から実行時に差し替え
  可能で、ポリシー単位の上書き（クラスプロファイルへ
  フィールド単位でマージする reflexion 拡張、ML-03）も
  持てます。管理側は閾値なしのままです。
- **プラグインは VPP feature ノード**（`reflexion-fwabf`）で、
  `ip4-unicast` arc 上の `ip4-lookup` の前に座り、IPv6 拡張
  では `ip6-unicast` arc 上の `ip6-lookup` の前にも座ります。CLI と
  バイナリ API は fwabf 互換で、原典エージェントの CLI
  フィクスチャが golden テストになり、統計は原典の形状
  （ポリシー matched/applied/dropped/fallback、ラベル
  hits/misses/enforced hits/misses）を保ち、エージェントが
  `get-router-stats` のために管理側 ID へ戻します。
- **カーネルデータプレーンでは、同じポリシーがパケット
  ではなく経路を操舵します**: エージェントは `ip rule`
  優先度とルーティングテーブルの帯域（20000 以降／
  200 以降。ルーティングデーモン自身の割当と衝突しない
  よう割り当て — 設計 12.3）を所有し、ポリシーの
  ルール毎に rule＋テーブルを1つずつ持ち、常駐の操舵
  ループが品質モニタからの選択を同じ ml-core エンジンで
  再評価します（priority／link-quality／load-balancing。
  by-destination は rule の除去、drop は blackhole
  経路）。load-balancing は ECMP マルチパスになります
  — カーネルはフローハッシュで分散し、プラグインの
  パケット毎分散とは違います。この差はポリシーが
  記述される場所で文書化します。wan-rx attach は経路
  レベルでは表現できず、数えて注記する縮退になります。
  IPv6 ルールは `ip -6` の rule／テーブル空間で同じように
  操舵し、帯域スロットはファミリ別に割り当てます。
  cradle には multilink の形がありません（その eBPF
  転送はカーネルのポリシー経路を参照しません）。

完全な仕様は
`docs/edge/phase5/phase5-multilink-node-design.md`
です。
