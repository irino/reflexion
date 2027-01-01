<!-- SPDX-License-Identifier: Apache-2.0 -->

# 互換性マトリクス

reflexion が何と互換で、何の上で動き、どのコンポーネント版数が
ピン留めされていて、そして——主張と同じくらい率直に——何が
どこまで検証済みかを示す文書です。ここにある主張はすべて
リポジトリ内の記録（設計書、検証記録、未決事項登録簿）に
遡れるもので、検証が未了のところは主張を引き上げずに
その旨を書きます。英語版 `docs/compatibility.md` が正本で、
本書はその日本語版です。

現時点（2026-12-25）の状態：**プレリリース**。reflexion の
リリースはまだ切られておらず、タグもありません。ツリー内の
版数は `0.1.0` です。管理プレーンと agent の制御経路は
実地に動かしており、エッジの実トラフィック転送は Phase 6
単一 VM netns 版（第1〜第15弾、2026-12-13〜20）で kernel と
VPP+AF-XDP プレーンについて観測済みです（管理ワークフロー
経由の転送・NAT・firewall・IPv6・トンネル、統一保存形式での
kernel LAN-NAT 1:1、AF-XDP⇔kernel プレーン切替、AF-XDP
LAN-NAT 1:1、kernel tc HTB QoS（逆向き policer 含む）、
strongSwan IKEv2 PSK 脚、AF-XDP QoS マーキング／policing
（第14弾、P6-07b PASS）、VPP ikev2 脚（第15弾、P6-13e
PASS、F45 実機解消確認：トンネル ping/iperf 双方向、ESP
encrypt 7,181／decrypt 81,585、crypto error 0、ip4-local
未知プロトコル増加なし、撤回クリーン・DIA 復旧、2回目
apply 冪等——ED-02a.2 はこの範囲で残り脚なし。第19弾では
P6-13b が両プレーンとも PARTIAL（生成・保存・秘匿・VPP
local-key 投入・撤回クリーンは実機証明済み、交渉は F50
identity 形式で失敗しパッチ164でコード修正済み）、F23
陳腐化 AF_XDP 付着検知は実機 PASS（稼働中 VPP 下で再作成
した netdev への apply が名前付きで失敗し何も適用されず、
VPP 再起動後の復旧で交通回復。初回 apply は F51 に当たり、
パッチ165でコード修正済み）。第20弾（2026-12-22）では
P6-13b kernel が PASS（F50 実機解消確認。ED-02a.1 の単一VM
残件は閉じたが、VPP⇔VPP 証明書交渉と再配布完全証明の
多VM残件で部分合格のまま、kernel⇔VPP 証明書制限も存続）、
AF-XDP multilink 中核脚は F52 で FAIL（カウンタ／label hits
は priority/swap 順に動くが操舵交通はブラックホール、
carrier-down failover 不成立、素 DIA 正常。ED-02b.2／
ML-01a 不合格）、VPP 再起動脚は PARTIAL（F51 の broken
pipe は消え初回 apply は再接続して CLI 実行まで到達、
パッチ159の dump 照合再投入が動作し watchdog restore は
約52秒で収束したが、初回 apply は F53 インタフェース作成
競合で502）。F52・F53・F54 はパッチ167〜169でコード修正
済み・実機再検証は第21弾待ちで、閉じた親はなく親21件
不変）。第21弾（2026-12-22）では AF-XDP multilink 中核
再検証が PASS（F52 実機解消確認：neighbor 未解決 ml-on、
交通双方向、priority/swap hits と対向捕捉 egress、撤回
クリーン）し F54 削除拒否も PASS、carrier-down は
failover 不成立を観測（パッチ172〜173前。ホスト carrier
feed は同パッチで実装済み、timed 脚は第22弾待ち）、
VPP 再起動脚は新規 F55 で PARTIAL（F51/F53 消滅、
watchdog 約38秒収束、初回 apply は backend 固定10秒
job タイムアウトで502、パッチ171でコード修正済み・
再検証第22弾待ち）。ED-02b.2／ML-01a 閉鎖は主張せず
（carrier timed、品質／IPv6／override／
load-balancing、kernel 脚が残る）、閉じた親なし。
正確な範囲は
下記検証境界を参照）。
第22弾（2026-12-23）では carrier timed 脚 P6-09b が
PASS（中断1.03秒・欠落4発、hits は生存 WAN へ移動、
carrier up 約3秒で failback。ホスト carrier feed
実機確認）し、VPP 再起動脚は新規 F56 で PARTIAL
（F51/F53/F55 消滅を確認——初回 apply は36.0秒で
名前付き応答——したが F44 linux-cp 読み戻しで502。
watchdog restore と2回目 apply は即収束。F56 は
パッチ175でコード修正済み・再検証第23弾待ち）。
ED-02b.2／ML-01a 閉鎖は依然主張せず（品質再選択・
IPv6・override・load-balancing と kernel 脚が第23弾に
残る）、閉じた親はなく親21件不変。
第23弾（2026-12-23）では再起動直後初回 apply 脚が
PARTIAL で F56 が継続し（パッチ175の再投入2回が
発火しても経路は載らず、35.8秒で502・
configVersion 不変。後の apply は200で交通復旧。
根本原因——linux-cp pair の存在前の `lcp-sync`
再投入と tap アドレス同期の欠落——は証明済みで
パッチ177でコード修正済み、実機再検証は第24弾
待ち）、AF-XDP の品質再選択（netem delay400 で
約15秒で WAN-B へ、約30秒で復帰）・
load-balancing（両 label に hits）・ポリシー毎
override が PASS、IPv6 multilink は新規 F57 で
FAIL（policy6 matched 113,920／applied 0／
fallback 113,920、素の routing のみ。原典に
`gateway6` は無く v6 next-hop の供給源は本人の
設計判断で、パッチ178は名指しのみ）、kernel
multilink 脚は新規 F58／F59 で FAIL（初回 apply の
未存在 steering table、ECMP の `table` argv 位置。
table 事前作成で priority／swap／品質は動作。
パッチ179でコード修正済み・実機再検証待ち、kernel
carrier timed は未測定）でした。ED-02b.2／ML-01a
と ED-02b.1 は閉じず、閉じた親はなく親21件不変
です。F57 の `gateway6` 拡張はコード実装済み
（第1段階パッチ181〜182 backend／frontend、
第2段階パッチ183〜185 agent プレーンと family 毎
品質。ピン留め VPP プローブのみ）で、実機再検証は
第24弾 IPv6 steering 脚待ち。合格は記録せず
親21件不変。
DPDK トラフィック脚と cradle は未検証で、multilink
実トラフィックは AF-XDP 中核が第21弾で PASS（F52 実機
解消）し carrier timed 脚も第22弾で PASS、品質
再選択・load-balancing・override も第23弾で PASS、
kernel multilink＋carrier timed と kernel IPv6
steering も第24弾で PASSしたものの、AF-XDP IPv6
steering 静的候補中核は第25弾で PASSし、cradle
冷状態 IPv6（F68）は第30弾でA tcx prepend中核が成立したものの厳密条件未達で、再検証は第33弾で実施し、残件は第34弾メンバー間L2脚で証明済み（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（本人決定2026-12-26：switch意味論受容、メンバー隔離は実装しない）（第33弾：脚1 F74 PARTIAL、transit中核は実機成立——SVI echo・client1⇔client2 transit IPv4／IPv6双方向全て5/5（撤回・再apply後も）、iperf約338／296 Mbit/s sender SUM、WAN-A L3 hopでTTL／hlim減衰、パッチ214 datapath実効はtransit中核について証明済み——も、LAN ARP request 1件・NS 1件がもう一方のbridgeメンバー（wan-b）へfloodし「LAN ARP／NS漏れなし」条件未達。脚2 MLD PARTIAL／未証明、広窓（join・query注入・遅延待ち）でもkernel生成report捕捉なし、crafted reportはLAN捕捉・WAN放出なしの補充のみ。脚3 RA PARTIAL／未証明、形状内にRA daemon不在、RSはLAN捕捉・RA応答なし・WAN放出なし。脚4直接deb未実施、apt候補がピンと一致しフォールバック経路を通っていない。脚5 F75 VLANは制限記録のみで再検証脚なし。VM cleanup完了configVersion 1129。漏れコピーはpunt後kernel bridge floodingと判定（確定に近い。cradle XDPはplain bridge BUMをfloodせずピン留め逆アセンブルで確定、TC l2_switchへはpuntのTCX_PASSがtcx chainを終了させるため到達しない）。BUMを全メンバーへfloodするのはVPP bridge domain・cradle L2_MEMBERS・kernel bridge三面共通のswitch意味論であり、漏れなし条件はswitch意味論では原理的に満たせず、メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（datapath変更なし）。第33弾のホスト発BUM非漏れ1件は第34弾で再現せず、ホスト発BUMは両メンバーへ到達しました。F75は制限明記のみで修正未着手、VLAN本実装時判断）として残ります（未決事項 ED-02）。第24弾
（2026-12-24）では VPP 再起動直後初回 apply 脚も
PASSしました（F56 実機解消確認、パッチ177：
5.1秒で200、configVersion 773→774、保険不発、
gateway6 なし形状）。kernel multilink＋carrier
timed は PASS（欠落1発、0.42秒、failback。F58 の
v4 未存在条件は未再現で、v6 未存在 table の初回
apply は200）、IPv6 steering は kernel PASS／
AF-XDP FAIL（F60：gateway6 保存時の全 apply が
502、導出 `::/0` がホスト RA 既定経路に負けて
VPP FIB に載らない）でした。ED-02b.2／ML-01a と
ED-02b.1 は閉じず、閉じた親はなく未決親21件不変
です。F60 は2026-12-25に WAN デフォルト経路候補
モデルでコード修正済みです（本人方針：IPv4 は
原典互換、IPv6 も同じポリシー。gateway／
gateway6、DHCP／RA／NetworkManager 学習、運用者
デフォルトが metric で転送 FIB 内のみで競合し、
ホスト管理デフォルト経路は奪いません）。実機
再検証は第25弾（2026-12-25、単一VM netns版）で
判定どおり、格上げなしに実施しました。AF-XDP
静的候補中核は PASS（metric 順序／swap、同 metric
ECMP、link-local gateway6、ホスト main 既定経路
不変、F60 の502解消）、carrier／monitor／再起動／
撤回は PARTIAL（F61：overlay 変化が sync の Noop
に吸収され再収束が走らず、VPP 系 carrier の読み先
も tap だった。パッチ191で runtime 再収束経路を
新設し carrier は物理 netdev 解決に修正）、kernel
は PARTIAL（F62：table 199 未存在読みで初回 apply
が502、補足では交通成立。パッチ192で未存在を空
扱いとし分類器を一元化）、cradle は FAIL（F63：
版差ではなく読み戻しコマンド形式の誤り、vtysh
brace 形式対 native yaml 形式、両版実物プローブで
一致確認。パッチ193で native YAML 読み戻し、error
reply 拒否検査、bgp redistribute kernel→connected
（kernel 経路再配布なし制限）、ピン 26.12.4＋直接
deb フォールバック＋hold に修正）、運用者／Tunnel／
学習は PARTIAL（F64 候補：ラボ注入失敗、RA 衝突・
DHCP onlink 不足＋F61 に隠れた未検証。製品修正
なし。Tunnel 非再帰は未実施）、プレーン切替は
PARTIAL でした。F61〜F64 の実機再検証は第26弾
待ちで、ED-02b.1／b.2・ML-01a は閉じず、閉じた
親はなく未決親21件不変です。本番検証済みのデータプレーンは
ありません。未決の全リストは
[open-items.ja.md](open-items.ja.md) で、本書はその
利用者向け要約です。

## バージョニング

reflexion 自体の版数はスタック全体で1つです。backend、
frontend、api-client、agent、VPP プラグインは同一版数で
一緒にリリースします。これらは互換性で結合しており
（agent と backend はデバイスプロトコルを、frontend と
api-client は Northbound 契約を共有）、コンポーネント毎の
独立版数は、誰も検証していないサポートマトリクスを
含意してしまうためです。ツリー内の全クレートが
`Cargo.toml` にその版数を持ちます。

- 方式は [Semantic Versioning](https://semver.org/) の
  pre-1.0 読みです。版数が `0.MINOR.PATCH` の間、`MINOR` は
  機能追加（破壊的変更を含みうる）、`PATCH` は修正のみ。
  プレリリースを切る場合は `-alpha.N` / `-beta.N` / `-rc.N`
  接尾辞を使います。リリースの git タグは `vX.Y.Z` です。
- 現在の版数は `0.1.0`、未リリースです。タグを打った時点で
  これが初回リリース版数になります。それまでは変更履歴の
  `[Unreleased]` 節が作成中のリリースノートです
  （手順は [../CHANGELOG.md](../CHANGELOG.md)）。
- `1.0.0` は、エッジデータプレーンが本番検証済みになった
  時点——Phase 6 の実トラフィック検証（ED-02）完了——かつ
  配備済みデバイスへのアップグレード経路（OP-09）が
  存在する時点に取っておきます。それまでは `0.x` が
  正直な信号です。

スタックに付随する、reflexion の版数**ではない**2つの数字：

| 数字 | 現在値 | 意味 |
|---|---|---|
| 互換版数 | `6.5.1` | reflexion が相手に提示する flexiWAN プロトコル／API 版数。agent は 6.5.1 デバイスとして登録・通信し、backend は fork と同じ版数ウィンドウを受け付けます。互換ベースラインが変わる時だけ動きます。 |
| golden master リビジョン | `6.5.1-reflexion.1` | ピン留めした Northbound 契約 `reference/golden-master.yaml`（155操作・100パス・171スキーマ）のリビジョン。`-reflexion.` の後の数字は、ベースラインを変えずに golden master の形状を訂正した時（パッチ52の整形など）に増えます。ベースライン変更時は `6.5.1` 部分が動きます。 |

変更履歴のリリース項目は、この3つの数字と下記のピン留め
コンポーネント版数を明記します。

### agent／backend のアップグレード互換ウィンドウ

アップグレードの単位はロックステップ版数です。agent は
プロトコル版数ではなく reflexion 版数へアップグレードし、
提示プロトコル版数（`6.5.1`）はそれに連動しません。サポート
ウィンドウはロックステップの言葉で述べます：

- **同じ `0.MINOR` 系、PATCH 差は任意**：サポートします。
  PATCH は修正のみ（上記）なので、同じマイナー系の agent と
  backend は相互運用でき、パッチアップグレードはデバイス側を
  先にしても backend を先にしても構いません。
- **`0.MINOR` が1つ違い**：アップグレード期間中はどちらの
  向きでもサポートします——backend を先に上げてから agent を
  順次上げる（agent 自己アップグレード、ユーザーガイド5.4節）
  か、デバイス側の修正を待てない場合は agent を先に上げます。
  MINOR は破壊的変更を含みうるため、このウィンドウは移行経路
  であって定常状態ではありません。フリートをマイナー系を
  またいで放置しないでください。
- **`0.MINOR` が2つ以上違い**：サポートしません。間の
  マイナー系を経由してください。
- `1.0.0` 以降は同じ形を MAJOR の言葉で読みます（原典の
  「1メジャー前まで」ルール）：同じメジャーは任意のマイナー、
  移行中は1メジャー違いまで、それ以上は不可。

機械的な半分は agent がデバイス側で強制します。実行中版数より
新しくない目標への指示は、運用者が明示的に強制しない限り
拒否され、差し替え後の agent がヘルスウィンドウ内に backend
へ再接続できなければ自動でロールバックします（ユーザーガイド
5.4節）。上記ウィンドウは運用者がスケジュールするポリシーで
あり、プロトコルが交渉するものではありません。

## flexiWAN 互換性

互換ベースラインは **flexiWAN v6.5.1 の aikonlee fork**
（コミット `0fc7616`）で、上流 flexiWAN v6.3.37 の完全な
上位互換であることを確認済みです（OpenAPI 91→96パス、
削除なし。[aikonlee-vs-upstream-diff.md](aikonlee-vs-upstream-diff.md)
参照）。golden master はその fork の仕様から導出し、
実測挙動で訂正したものです
（[golden-master-decisions.md](golden-master-decisions.md)、
[golden-master-diffs.md](golden-master-diffs.md)）。

| 表面 | 互換性 | 検証 |
|---|---|---|
| Northbound REST API | golden master の全155操作を実装。文書化されていない挙動（ログイン経路、`Refresh-JWT` ヘッダ、`APIKEY` 単独は401）を含む。backend の生成 OpenAPI は157操作で、差の2件は reflexion のデバイスチャネル操作。golden master との形状の乖離はすべて理由付きで `backend/openapi-deviations.yaml` に記録し、CI で diff します。 | golden master に対する契約テスト、frontend↔backend の合格確認。実 Turnstile キーでのライブ captcha は未実施（BE-01）。 |
| デバイスプロトコル（agent↔backend） | 登録、WebSocket チャネル、ジョブ語彙、`sync-device` リクエストセット、チャンク分割付き zlib+base64 応答形式——fork の形状そのままで、提示プロトコル版数は `6.5.1`。 | 実地に通したのは2方向：reflexion agent↔aikonlee Node backend のライブ相互接続と、本人の VM 上での reflexion agent↔reflexion backend（登録・接続・適用）。**原典 flexiEdge agent↔reflexion backend は未実施で、主張しません。** |
| エッジ設定の意味論 | リクエストセットは原典 agent が生成するのと同じ構成要素へ変換され、プレーン毎の描画は下記のとおり。意識的な逸脱は設計書に記録し、[既知の制限](#既知の制限)に要約します。 | 変換層フィクスチャとプラン形状テスト。生成 FRR テキストは `vtysh -C` で構文受理。Phase 6 第2〜第7弾で管理ワークフロー適用が稼働中 FRR へ管理経路をインストールした（カーネル FIB と、AF-XDP では linux-cp 経由で VPP FIB）。FRR 話題一式は第16〜第18弾で実施（単一 VM netns 範囲）：kernel P6-11a は第17弾で PASS（IF-OSPF のみ・G1 確認、OSPF Full/BGP Established・交換、`sendCommunity` 両形式・G2 確認、再配布対向可視性は補完脚で証明し gateway 対向自身形状の留保付き、`get-bgp-status` 実データ・収束）、AF-XDP P6-11b は第18弾証拠で PASS（F47/F48 修正を実機確認：VPP IF/tap MTU 1500 が保存値と手動修正なしで一致、OSPF Full/DR、BGP Established、ttl-1 diverted カウンタ増加・ip4-icmp-error 不変、カーネル＋VPP FIB 経路、順方向 client ping／iperf 529 Mbit/s、冪等・撤回・DIA 復旧。明示 `wanNatEnabled=True` 下で逆向き開始 ping が NAT44 out2in `no translation` で落ちるのは本人決定2026-12-21で原典 NAT 意味論として受容し本脚 N/A、条件は順方向交通＋広告・収束に狭小化、広告プレフィックスへの identity 自動追加はセキュリティ後退として不採用）、P6-11d は第18弾で PASS（ACL `deny any` 本体保持、新規 NO_MATCH journal なし）、trace P6-16a は ping レート受入で第18弾証拠により PASS（本人決定2026-12-21、F49 プローブ後：無交通 `traces:[]` 確認、ping 交通で実 trace 行・武装解除。iperf 高レート捕捉が verb・手動 vppctl ともないのは VPP AF-XDP 入力の捕捉挙動で、プローブで verb 欠陥でないと証明済み——全スレッドバッファ読み取り、レート／サイズ／数／順序／セッションをピン留め VPP で排除——高レート捕捉は原典 trace 契約同様に保証外）。ED-02d.1/ED-14a・ED-02d.2/ED-14b・ED-02e・AG-09a.1 はこの範囲で合格です（ED-14）。 |
| 管理 UX | リソース画面、フィールド単位エディタ、3つのダッシュボードで原典の管理画面をカバー。agent ローカル Web UI は原典画面を再現。世界地図は海岸線データセットなしの座標プロット（UI に明記）。 | frontend ホストテストと wasm ビルド。デスクトップは CI でのコンパイル確認のみ。スクリーンショット未整備（PP-09）、モバイル対象なし（FE-01）。 |

## 対応プラットフォーム

| コンポーネント | プラットフォーム | 備考 |
|---|---|---|
| エッジホスト | **Ubuntu 26.04** | 選好ではなく要件です（PP-02）。Edge Ansible が assert し、下記の VPP/FRR パッケージングは 26.04 のものです。検証済みの形は VirtualBox VM です（初回実地2026-12-05、Phase 6 第1〜第9弾も同 VM の単一 VM netns 版で veth ラボインタフェース——実 NIC ではありません）。ベアメタルは明示的な opt-in（`edge_target: baremetal`）で、管理インタフェース保護チェックと導入ガイド付きの設計上サポート、実機初回での検証待ちです（OP-08、縮小）。 |
| 管理 backend | Linux。PostgreSQL または組み込み SQLite | 管理 Ansible から、または SQLite ストアの単一バイナリとして動作。PostgreSQL のメジャー版数の下限は未宣言です（playbook はディストリビューションの `postgresql` パッケージを入れるか、外部 DB URL を受けます）。SQLite 単体形態は上限を明示して負荷実測済みです（実測ホストで250台は余裕、500台は取り込み単体まで。条件と PostgreSQL 移行閾値は [sqlite-standalone.ja.md](sqlite-standalone.ja.md)）。 |
| 管理 frontend | ブラウザ（wasm）。デスクトップビルドは CI でコンパイル確認 | デスクトップバイナリの梱包・実行は未実施。モバイルは先送り（FE-01）。 |
| 参照環境 | Ubuntu 24.04 / 26.04（aikonlee Node スタック） | `ansible/` 配下の aikonlee 用 Ansible は相互接続テスト用の*参照*システム再構築であり、reflexion のサポート主張ではありません。26.04 の通し実行と teardown は未記録（OP-03）。 |

## ピン留めコンポーネント版数

挙動が変わる箇所は正確にピン留めし、apt がドリフトさせない
よう設定しています。リリース項目はこの表を再掲します。

| コンポーネント | ピン | 入手元 | 備考 |
|---|---|---|---|
| VPP | `27.02-rc0~975-g84d995637` | FD.io `master` packagecloud リポジトリ、apt pin＋hold | 安定版 FD.io リポジトリに Ubuntu 26.04 ビルドが無いため daily ビルドです。VPP 27.02 正式リリース後は `fdio/2702` リポジトリへ切り替えて再 pin します（OP-05）。DPDK は別ピンではなく VPP 同梱の `vpp-plugin-dpdk` から。multilink と LAN-NAT のプラグインは VPP 26.06 ツリーでもビルド＋ロード確認済みですが、26.06 は検証ツリーであって配備ピンではありません。 |
| FRR | 10.5.x（VM 実測 `10.5.1-1ubuntu4.1`） | Ubuntu 26.04 アーカイブ | ディストリビューション版数以上のピンはなし。agent は vtysh テキストで駆動します。 |
| zebra-rs | `26.12.4` | zebra-rs プロジェクト自身の apt リポジトリ、ピン留め | 実 VM での `apt` 導入の通しは未確認（ED-05）。サンドボックス検証は .deb の直接ダウンロードでした。 |
| cradle-rs | `1.1.10` | 同リポジトリ、ピン留め | zebra-rs が起動・監督します。 |
| PostgreSQL | ディストリビューションのパッケージ、下限未宣言 | Ubuntu アーカイブ（管理 Ansible）または外部 | JSONB ドキュメントストア。プラットフォーム表を参照。 |
| SQLite | 同梱 libsqlite3（`libsqlite3-sys` の `bundled`） | backend バイナリにコンパイル | 単一バイナリ形態はホストの libsqlite3 に依存しません。 |
| strongSwan | ディストリビューションのパッケージ（`strongswan-swanctl`、`charon-systemd`） | Ubuntu アーカイブ、opt-in（`edge_strongswan`、既定オフ） | カーネル系 IKEv2。`strongswan-charon` は Ubuntu 26.04 で `charon-systemd` と Conflicts するため集合に入れません（F38、パッチ137）。2パッケージ集合は第12弾で上書きなしに実機導入・起動し（F38 実機確認）、strongSwan IKEv2 PSK の交渉・トラフィック脚もそこで合格しました（P6-13a、F40 実機確認。単一 VM netns 範囲）。 |
| Docker / ntopng | ホスト提供、opt-in（`edge_docker` / `edge_ntop`、既定オフ） | ホスト | applications サブシステム：agent はコンテナのライフサイクルと tap 配線を管理し、PF_RING/ntopng 自体は導入しません。実 Docker/ntopng 起動は実機確認事項です。 |

## 制御プレーン × データプレーン

制御プレーン＝ルーティング設定の所有者、データプレーン＝
転送の担い手。`cradle` は zebra-rs が必須です（zebra-rs が
エンジンを起動・監督し、経路を tee で流し込むため）。
他の組み合わせはすべて選択可能で、選択変更は full sync を
強制します。設計記録は [architecture.ja.md](architecture.ja.md)
§6 と [edge/phase5/phase5-design.md](edge/phase5/phase5-design.md)
§12 です。

**各セルは独立した主張です（パッチ83）。** 検証結果が動かすのは、
合格した登録簿サブ項目に対応するセル（と機能行）だけです。
カーネルプレーンのトラフィック合格は VPP+DPDK セルを検証せず、
VPP+AF-XDP の合格（単一 VM 版の veth 上を含む）は VPP+DPDK を
検証せず、FRR の合格は zebra-rs を、またその逆も検証しません。
どの組み合わせも他組み合わせの証拠で「検証済み」にはならず、
データプレーン全体の主張が本番検証済みになるのは、
[open-items.ja.md](open-items.ja.md) の ED-02/ML-01 の必須
サブ項目全件が合格した時だけです。N/A のセル（FRR × cradle）は
証拠で閉じる不足ではなく、cradle は構造上 zebra-rs 必須です。

|  | VPP+DPDK（既定） | VPP+AF_XDP | VPP+DPDK/af-packet WAN（ハイブリッド、ED-18a） | kernel | cradle |
|---|---|---|---|---|---|
| **FRR**（既定） | 原典互換の基本形。VM で Edge Ansible 収束を実地確認済み（P6-01a、2回目冪等）、DPDK vfio バインドと再起動永続化は virtio NIC で実証済み（ラボのリンク基準のみ未達、P6-02a PARTIAL）。**実トラフィック転送は未検証——DPDK トラフィック脚は多 VM／実機構成が必要です（ED-02a.3）。** | プランは DPDK と同一で NIC 接続方式だけが異なります。収束を実地確認済み（P6-01c）で、転送・NAT・firewall（P6-03b）、IPv6（P6-04b）、ポート付き VXLAN トンネル（P6-05b）を単一 VM netns 版（veth 媒体、第5〜第7弾）で実トラフィック検証済み。LAN-NAT 1:1 は第10弾で実トラフィック検証済み（P6-06b：F33 再設計を実機確認——FRR dummy 経路／linux-cp 部分、identity mapping、F26 arc 再 attach 単一含む）、QoS 適用部分集合の脚は第14弾で実トラフィック検証済み（F36 機構2・F41・F43 を経て P6-07b PASS：DSCP EF/AF11 がワイヤに出て ECN 保持、bad チェックサム0、skip17 classify hits、policing 区別、arc 順序 sv-reassembly → policer-classify → dscp-mark → nat-pre の読み戻し、撤回・再適用クリーン。逆向き NAT44 inbound 開始 ICMP loss は合格条件外として記録。VLAN タグ付きインタフェースは既知の制限）、VPP ikev2 脚は第15弾で実トラフィック検証済み（F39・F42・F44・F45 を経て P6-13e PASS：SA 成立、トンネル ping/iperf 双方向、ESP encrypt 7,181／decrypt 81,585、crypto error 0、ip4-local 未知プロトコル増加なし、gre0 rx 増加、10.100.0.5 解決、2回目 apply 冪等、撤回クリーン・DIA 復旧。単一 VM netns 範囲）（ED-02a.2 はこの範囲で完了、残り脚なし）。FRR 話題脚は第18弾（単一 VM netns 範囲）で P6-11b がその証拠で PASS（本人決定2026-12-21。F47/F48 修正を実機確認：VPP IF/tap MTU 1500 が保存値と手動修正なしで一致、OSPF Full/DR、BGP Established、ttl-1 diverted カウンタ増加、ip4-icmp-error 不変、カーネル＋VPP FIB 経路、順方向 client ping／iperf 529 Mbit/s、2回目 apply 冪等、撤回クリーン・DIA 復旧。明示 `wanNatEnabled=True` 下の逆向き開始 ping 遮断は原典 NAT 意味論として受容し N/A、routed-WAN の双方向開始は `wanNatEnabled=false` か明示 inbound 規則、確認脚は任意で後弾同乗可）、P6-11d PASS（ACL `deny any` 本体保持、新規 NO_MATCH journal なし）、trace P6-16a は ping レート受入でその証拠により PASS（2026-12-21決定、F49 プローブ後：無交通 `traces:[]` 確認、ping 交通で実 trace・武装解除。iperf 高レート捕捉が verb・手動 vppctl ともないのは VPP AF-XDP 入力捕捉挙動で verb 欠陥ではなく、高レート捕捉は保証外）。ED-02d.2/ED-14b・ED-02e・AG-09a.1 はこの範囲で合格。multilink 中核脚は第20弾（単一 VM netns 範囲）で F52 により FAIL：ポリシー投入成立、matched/applied カウンタと label hits は priority/swap 順に動くが操舵交通はどちらの WAN からも出ずブラックホール（ping 双方向100% loss、対向捕捉なし）、carrier-down failover 不成立（hits は断側 WAN に増え続けた）、素 DIA 正常で wanNatEnabled=false 逆向き到達確認、撤回で交通復旧。ED-02b.2／ML-01a 不合格、F52 はパッチ167でコード修正済み。第21弾再検証 PASS：neighbor 未解決 ml-on、交通双方向、priority/swap hits と対向捕捉 egress、iperf 約315/364 Mbit/s、F54 削除拒否 PASS、撤回クリーン。carrier-down は観測のみで不成立（パッチ172〜173前、ホスト carrier feed 実装済み・timed 脚第22弾待ち）。ED-02b.2／ML-01a 閉鎖は主張せず。第22弾：carrier timed 脚 P6-09b PASS（中断1.03秒・欠落4発、failback 約3秒、ホスト carrier feed 実機確認）。ED-02b.2／ML-01a 閉鎖は依然主張せず（品質再選択・IPv6・override・load-balancing・kernel 脚が第23弾に残る）。第23弾：品質再選択 PASS（netem delay400 で約15秒で WAN-B へ、約30秒で復帰）、load-balancing PASS（iperf3 -P 8 で両 label に hits）、ポリシー毎 override PASS（絞った側だけ移動）、IPv6 multilink は F57 で FAIL（policy6 matched 113,920／applied 0／fallback 113,920、素の routing のみ。原典に gateway6 は無く v6 next-hop の供給源は本人の設計判断、パッチ178は名指しのみで steering 追加なし）、kernel multilink は F58／F59 で FAIL（下記）。ED-02b.2／ML-01a と ED-02b.1 は閉じていません。VPP 再起動脚は第20弾 PARTIAL（F53）、第21弾も F55 で PARTIAL（F51/F53 消滅、約38秒収束・交通復旧、初回 apply は backend 固定10秒で502。パッチ171修正済み・再検証第22弾待ち）。第22弾も F56 で PARTIAL（F51/F53/F55 消滅を確認——初回 apply 36.0秒で名前付き応答——F44 linux-cp 読み戻しで502、watchdog restore と2回目 apply は即収束。パッチ175修正済み・再検証第23弾待ち）。第23弾も PARTIAL で F56 継続（パッチ175の再投入2回が発火しても経路は載らず35.8秒で502・configVersion 不変、後の apply は200で交通復旧。根本原因は pair 存在前の lcp-sync 再投入と tap アドレス同期欠落と証明済み、パッチ177でコード修正済み・実機再検証は第24弾待ち）。第23弾も PARTIAL で F56 継続（パッチ175の再投入2回が発火しても経路は載らず35.8秒で502・configVersion 不変、後の apply は200で交通復旧。根本原因は pair 存在前の lcp-sync 再投入と tap アドレス同期欠落と証明済み、パッチ177でコード修正済み・実機再検証は第24弾待ち）。以下第20弾記録：F51 の broken pipe は消え（初回 apply は再接続し CLI 実行まで到達）、パッチ159の dump 照合再投入が動作し watchdog restore は約52秒で収束したが、初回 apply は F53 インタフェース作成競合で502（パッチ168でコード修正済み・再検証は第21弾待ち）。 | 実装済み（パッチ101–105）: LAN は DPDK、WAN はカーネル所有 af-packet、HTB ツリーは物理 WAN netdev 上。プレーン同一性、Ansible 描画／拒否、名前解決、事前検査、HTB 描画、撤回、ウォッチドッグは fixture 検証済み。**ライブ実行記録なし——実トラフィック下のシェーピング、撤回／永続化、性能は未検証（ED-18a.3–a.5、ランブック P6-22）。** ED-02 変種脚ではありません（判断 D7）。脚は ED-18 配下にあります。 | 収束を実地確認済み（P6-01b、プレーン排他収束含む）で、転送・NAT・firewall（P6-03c）、IPv6（P6-04c）、VXLAN＋GRE+xfrm トンネル（P6-05c/d）を管理ワークフロー経由・単一 VM netns 版（第3弾）で実トラフィック検証済み。LAN-NAT 1:1 は第9弾で AF-XDP 脚と同一保存ルール（パッチ126統一形式、F30 修正確認）の実トラフィック検証済み（P6-06c）、tc HTB QoS 脚は第10弾で実トラフィック検証済み（P6-07c：EF/AF11 マーキング、ECN 保持、チェックサム正常）で、逆向き policer 区別も第11弾で検証済み（F37：low 約21.8 対 high 約54.3 Mbit/s、EF 0xb8、AF11 0x28、bad cksum 0、P6-07c 退行なし）、strongSwan IKEv2 PSK 脚は第12弾で実トラフィック検証済み（P6-13a PASS：SA/CHILD 成立、トンネル経由双方向 ping、ESP カウンタ増加、撤回クリーン。F38/F40 実機確認。証明書形式 P6-13b は第19弾で PARTIAL（生成・保存・秘匿は実機証明済み、交渉は F50 identity 形式で失敗）、第20弾で PASS（パッチ164の F50 修正を実機確認：鏡像 CN= identity、トンネル ping/iperf 双方向、ESP カウンタ増加、撤回クリーン）——ED-02a.1 の単一VM残件は閉じた）（ED-02a.1 は VPP⇔VPP 証明書交渉と再配布完全証明の多VM残件で部分合格、kernel⇔VPP 証明書トンネルは記録済み制限）。FRR 話題脚は第17弾（単一 VM netns 範囲）で P6-11a PASS（IF-OSPF のみ・G1 確認、OSPF Full/DR・BGP Established・プレフィックス交換、`sendCommunity` 両形式・G2 確認、再配布対向可視性は補完脚で証明し gateway 対向自身形状の留保付き、`get-bgp-status` 実データ・FRR 再起動なし収束）、P6-11d 骨格・生成名保持確認（ACL 本体不在）。ED-02d.1/ED-14a はこの範囲で合格。 | 非対応——cradle は zebra-rs が必須です。 |
| **zebra-rs** | 描画検証済み。linux-cp が FRR の場合と同様に zebra-rs のカーネル経路を VPP へ運びます。nexthop オブジェクト／seg6 経路が linux-cp 変換を生き残るかは未検証（ED-09）。 | 描画検証済み。linux-cp の留保は同上。 | 同じプレーン分類で zebra-rs とも選択可能。主張は上記ハイブリッド fixture 証拠であり、linux-cp の留保は同上で、ライブ実行記録はありません（ED-18a.3–a.5）。 | 描画検証済み。zebra-rs のライブ検証は静的経路の適用＋読み戻しまでで、OSPF/BGP/ポリシー YAML の読み戻しは未了（ED-04）。 | verb 配線実装済み（zebra-rs ドキュメント経由のネイティブブリッジ。トンネル/firewall/NAT は開示付きカーネルハイブリッド）。multilink 操舵はzebra-rs静的経路注入形式で実装済み（ED-08、パッチ98）、実機脚ED-02b.4は必須で第35弾予定です。cradle実機実行は第34弾まで記録済み（bridge／SVI／transit／ND／DIA証明済み、ED-02a.4話題一式は残件）。 |

データプレーンで形態が変わる機能。「VPP 系」列は共通の VPP 形態を
述べますが、その形態の検証は接続方式毎（AF-XDP、DPDK、
ハイブリッドは別々の主張）であり、一方の VPP 接続方式で
検証された機能はその旨記録され、他方を格上げしません：

| 機能 | VPP 系 | VPP+DPDK/af-packet WAN（ハイブリッド） | kernel | cradle |
|---|---|---|---|---|
| multilink | 完全形：`reflexion-fwabf` プラグイン、パケット単位選択、IPv4＋IPv6（拡張）、ポリシー毎品質オーバーライド（拡張）。制御プレーンはライブ確認済み、トラフィックは第20弾で F52 により FAIL、第21弾で AF-XDP 中核再検証 PASS（F52 実機解消、priority/swap egress 対向捕捉）。carrier-down failover は当時不成立でパッチ172〜173で実装済み、第22弾で timed 脚 PASS（P6-09b：中断1.03秒・欠落4発、failback 約3秒）し、第23弾で品質再選択（約15秒で WAN-B へ、約30秒で復帰）・load-balancing（両 label）・ポリシー毎 override が PASS、IPv6 multilink は F57 で FAIL（policy6 全 fallback、素の routing のみ。原典に gateway6 は無く v6 next-hop の供給源は本人の設計判断。パッチ178は名指しのみ）のため ML-01a は依然不合格（IPv6 steering が残る）。CLI トランスポートはピン版数 VPP ビルドで ACL 作成と統計リセットができず、バイナリ API が完全経路です（ML-06、本人の決定で開いたまま）。 | VPP 系と同じ（操舵はプラグインに残り、シェーピング済み WAN の HTB キューイング遅延を品質モニタが観測します）。実装済み、トラフィック未検証（ED-18a.3）。 | agent 専有の `ip rule`／テーブルによる経路レベル操舵、適格性エンジンは共通。load balancing は ECMP フローハッシュ（意味差を開示）。wan-rx attach は表現不可でプラン注記に計数。第23弾 kernel 脚は F58／F59 で FAIL（初回 apply が未存在 steering table で502、ECMP の table argv 位置。table 事前作成で priority／swap／品質は動作、carrier timed 未測定）。パッチ179でコード修正済み・実機再検証待ち、ED-02b.1 は閉じていません。 | zebra-rs静的経路注入形式（ED-08、パッチ98）：cradleのeBPFパイプラインはカーネルのポリシー経路を見ないため、選択はzebra-rs静的経路になります。load balancingはECMP、wan-rxは計数付き劣化。実装済み、実機脚ED-02b.4未実施（第35弾予定）。 |
| QoS | 分類・DSCP マーキング・inbound ポリシングを適用。outbound 階層スケジューリングは計数して開示し、適用しません（上流 VPP に HQoS 相当が無く、再移植は検討の上で見送り）。カーネル tc ホップ経由の送出スケジューリングは次列のハイブリッドプレーン（ED-18a）であり、本形態ではありません。 | 分類／DSCP マーキング／inbound ポリシングは VPP 系と同様に VPP 内、加えて VPP の DSCP マークでキーイングした tc HTB 送出ツリーを物理 WAN netdev に描画——スケジューリング行は適用され、数えて落としません。実装済み・fixture 検証済み。ライブシェーピング（クラスカウンタ、realtime 上限、借用、トンネル外側ヘッダマーキング）は未検証（ED-18a.3）。オフロードは判断 D4 で有効のままのため、GSO 下で HTB 会計は歪みます（ユーザーガイド2.1.1節）。 | tc HTB 送出ツリー＋DSCP 分類——HQoS の指定等価物。 | kernel と同じ tc HTB。 |
| IKEv2 | VPP ikev2 プラグイン。proposal はキーサイズ明示のピン留め CLI 構文で描画（F39 構文・鍵長と IKE/CHILD 交渉は第12弾 P6-13e で実機確認。ESP トンネルトラフィックは第15弾で実トラフィック検証済み、単一 VM netns 範囲で P6-13e PASS：トンネル ping/iperf 双方向、ESP encrypt 7,181／decrypt 81,585、crypto error 0、ip4-local 未知プロトコル増加なし、撤回クリーン、2回目 apply 冪等——F45 の保護 GRE 修正を実機確認。DPDK 接続形式 P6-13d は未実施）。replay 窓は 512（原典の 448 は2の冪でなく、上流の replay チェックは常時有効）。IKE SA 寿命は上流に概念が無く相手主導、PFS は主導・強制不可——残存制限として記録。証明書ファイルは applier が配置。証明書プロビジョニングは原典準拠で実装済み（パッチ161–163。P6-13b は第19弾で PARTIAL——生成・保存・秘匿・local-key・撤回は実機証明済み、交渉は F50——第20弾で kernel PASS、F50 実機解消確認）：端末上 RSA-4096 自己署名生成（openssl CLI、CN=machineId、360日、鍵は端末外に出ない）、backend 保存・再配布・30日ローテーション。再配布の完全証明は両端管理待ち、VPP⇔VPP 証明書交渉は多VM。F50（パッチ164、第19弾発見、kernel 形式は第20弾で実機確認）：strongSwan 証明書 remote.id は CN=<machineId> 描画（CN のみ証明書に SAN 無し、原典 openssl 形式を維持）、VPP は原典どおり両 id トンネル修飾 fqdn 描画。kernel⇔VPP 証明書トンネルは記録済み制限のまま（CERT 無し修飾 FQDN 対 CN= 期待）。 | VPP 系と同じ（VPP ikev2 プラグイン）。スケジューリング用トンネル外側ヘッダ DSCP マーキングは ED-18a.3 で、トンネル形式毎に未検証です。 | swanctl 描画による strongSwan（端末生成証明書の local.certs 含む。P6-13b は第19弾で PARTIAL、第20弾で kernel PASS・パッチ164の F50 修正を実機確認。ED-02a.1 は多VM残件で部分合格）。モデルに DPD パラメータ自体が無いため strongSwan 既定が支配。削除した接続定義は charon 再起動まで残ります（swanctl に unload が無い）。 | kernel と同じ。 |
| LAN NAT 1:1 | 自前プラグイン `vpp-plugin-lannat` で意味論を再現。第10弾で AF-XDP 実トラフィック検証済み（P6-06b、F33 再設計確認、F26 arc 単一含む）。 | VPP 系と同じ。トラフィック未検証。 | nftables。第9弾で単一 VM netns 版・AF-XDP 脚と共有する統一保存形式の実トラフィック検証済み（P6-06c）。 | nftables（開示付きカーネルハイブリッド）。トラフィック未検証。 |
| SRv6 | どのプレーンでも verb が SRv6 を描画しません（verb 集合に locator/SID フィールドが無い）。linux-cp 変換範囲は未検証（ED-09）。 | VPP 系と同じ。 | — | zebra-rs は SRv6 ネイティブですが、写像元の flexiWAN verb がありません。 |

第35弾のcradle判定：第35弾（2026-12-27、cradle完成脚）は全脚実施しました：A2 IPv6 PASS、B1 multilink中核 PASS、B2 quality PASS、B3 carrier PASS、B5 ECMP PASS。A1 NAT／firewall FAIL（F76）、A4 LAN-NAT FAIL（F76）、A3 tunnel FAIL（F77）、A7 IKEv2 FAIL（F78）、A5 QoS FAIL（F79：HTB上限は実効、DSCPマーキングと逆向きpolicer区別なし）、A6 PARTIAL、B4 IPv6 multilink PARTIAL（priority脚はラボpeerアドレス喪失で未証明）、B6 tunnel egress blocked（前提A3 FAIL）、B7 PARTIAL／BGPはFAIL（F80：zebra-rs文書拒否）、B8 blocked。開示noteは全applyで不在でした（F81）。VM cleanup完了、configVersion 1270。閉鎖主張なし（ED-02a.4／b.4、ED-08、ED-02f.4、ED-04d、AG-09bはいずれも全脚合格ではありません）、未決親21件不変。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。
互換マトリクスのcradle列はこの判定どおりで、firewall deny／LAN-NAT／tunnel／IKEv2は「kernelと同じ」ではなく不成立（F76〜F78）、QoSは上限実効・マーキング／逆向きpolicerなしの開示受容（F79）、masquerade単独は未執行のまま開示＋様子見です。

第36弾のcradle判定：第36弾（2026-12-27、F76〜F78橋渡しpuntプローブ。プローブ弾であり、手作業成立は方式証明までで製品合格ではありません）は全脚実施しました：脚0ガード・F81成立（masquerade単独は開示noteが実態一致でapply成功、firewall deny／LAN-NAT／tunnel／IKEv2はいずれもHTTP 502で形状名指し拒否、configVersion不変、部分適用なし、DIA維持）。F76は部分成立で橋渡し中核が成立しました（routed port宛IPv4をcradle_tcより前の手作業tcx puntでkernelへ渡すとmasqueradeとLAN-NATが双方向成立し、fragment／ICMP error、priority／swap steering、bridge回帰も成立、関係捕捉に平文・未変換egressなし）が、firewall denyは製品描画形では不成立でした：fwd VRF配下ではnftables forward hookのINが物理ingress名でなくfwdになるため、iifname描画の是正が必須です（F76副機構、新規番号なし）。load-balancingは分散しませんでした（kernel tableの単一nexthop、egressはWAN-B単独。未成立として開示）。punt併用でDSCPマーキングはワイヤに出ましたが（EF）逆向きpolicer区別は依然なく（F79残件）、HTB上限は実効のままでした。遷移漏れ窓の定量は未実施です（開示）。F77は不成立でした：tunnel decapはXDP段（cradle_xdp）で消費されTC puntに届かず、enslavement／静的neigh／port化／GREの各形とも交通不成立でした。F78は部分成立でした：charonをfwd VRFで起動するとSAが確立し再起動後も再確立しましたが、内側交通は不成立（F77依存）でpeer-origin initiateも未成立でした。fail-closedは保持され平文egressはありませんでした。新規欠陥なし。VM cleanup完了、configVersion 1388、全インタフェース未割当、AF-XDP復帰、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していません。同時進行の本実装（別担当）ではF76 punt拡張A（routed port宛IPv4をreflexion_puntでkernelへpuntし、nftables forward／input／classifyのiifnameをfwd VRF下でも効く形へ是正）を製品コードへ入れますが、ガード解除は本実装＋再検証合格後で、本パッチ群では解除しません。tunnel／IKEv2ガードは維持します。F77／F78はDプローブ（routed portのeBPF無効化）か制限正式化かの次段判断として残し、ここでは決めません。 上表のcradle列はF76本実装と再検証合格まで第35弾判定のままで、masquerade単独は開示＋様子見のままで執行されません。

第37弾のcradle判定：第37弾（2026-12-27、F76 punt再検証。ガード一時解除は検証ビルドのみで、製品ビルドのガードは維持）は全脚実施しました：脚0ガードPASS（deny outbound／inbound、port-forward、LAN-NAT、tunnel none、IKEv2 PSKはいずれもHTTP 502で形状名指し拒否、configVersion不変、DIA維持）。脚1 masquerade PASS。脚2 punt直接証明PASS（tcx順序reflexion_punt→cradle_tc、routed_macs、run_cnt増加）。脚3 QoS PASS（HTB上限実効、DSCP EFがワイヤ到達。逆向きpolicer区別が出現しましたが記録のみで、F79の格上げはしません）。脚4 steeringはラボ形状補充後にPASS（priority／swap）、load-balancingは単一egressのみで開示残件です。脚5 bridge PASS。脚6遷移・再起動PASS。脚7遷移漏れ窓は漏れありで合格主張なし（合計1,044件、10クラスタ、各約0.19〜0.24秒、全件未変換、定常時denyは実効、機構未確定）。脚8a deny PASS、8b LAN-NAT 1:1 PASS、8c inbound deny-all PASS、8d port-forward FAIL（新規F82）、8e deny＋LAN-NAT併用PASS。F82は、backend syncgenが`classification.destination.ipProtoPort`の中身を`destination`直下へ平坦化する一方、agentは`destination.ipProtoPort.interface`を読むため、保存形状のport-forward（および同型のnat1to1）が全プレーンで常にapply失敗する欠陥です。パッチ225で修正済み、実機再検証待ちで、合格主張はしません。VM cleanup完了、configVersion 1482、全インタフェース未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除しません（deny／LAN-NAT／tunnel／IKEv2維持）。遷移漏れ窓の機構切り分けとガード解除判断は次段です。上表のcradle列はF82実機再検証とガード解除判断まで判定どおりとし、masquerade単独は開示＋様子見のままです。
第38弾のcradle判定：第38弾（2026-12-28、F82実機再検証、遷移漏れ窓の機構確定、F83）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；cradle（検証ビルド、deny/LAN-NATガードのみ解除）はport-forward PASS、nat1to1 PASSで未変換LAN送信元はワイヤに出ず、edgeAccessはPARTIAL；kernelはport-forward PASS、nat1to1 PASS、edgeAccess PARTIAL；AF-XDPは3形状とも交通成立だがPARTIAL。F82は3プレーンとも実機解消した。edgeAccessは指定外WANで全プレーン素通し（ACLは指定interfaceにのみ付き、他WANにinboundポリシーが無い）で、番号付けせず意味論観測として記録する。inbound deny-allを全WANへ広げるかは本人判断で、ここでは決めない。脚2遷移漏れ窓は機構がnft側と確定し、合格主張なし（1,276件、12クラスタ、各約0.185〜0.242秒、全件未変換。クラスタ中もpunt run_cntは全量継続し、nftサンプラがテーブル不在・不完全を捕捉——rebuild_nftのflush→delete→逐次再投入の窓。定常時deny実効）。パッチ227で修正済み（単一の原子的なnft -f -トランザクション）、実機再定量待ち。新規F83：AF-XDP inbound ACL撤回が毎回502 acl_del retval -142 ACL_IN_USE_INBOUND（plan順撤回が適用中のまま削除し、オブジェクトが未適用で残留）。パッチ228で修正済み（detach先行）、実機再検証待ち。VM cleanup完了、configVersion 1613、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していない（deny/LAN-NAT/tunnel/IKEv2維持）。ガード解除とedgeAccess他WAN意味論は、第39弾再検証後の次段判断である。
第39弾（2026-12-28、漏れ窓再定量、AF-XDP ACL撤回、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；脚1漏れ窓再定量PASS（deny対象UDP 500pps＋masquerade 500pps、再構築12 applyで未変換漏れ0件、masq捕捉39,924件全件変換済み、LAN送信元0、nftサンプラ4,512件でテーブル不在0——パッチ227が実機で漏れ窓を閉じた）；脚2 AF-XDP ACL撤回は撤回PASS（port-forward／nat1to1／edgeAccessとも撤回apply全て200、ACL残留なし、撤回後交通拒否——F83実機解消。edgeAccess他WAN到達607 Mbit/sは同型の意味論観測として記録し判定に混ぜていない）、outbound policy全撤回も200・残留なしだがdeny執行自体が不成立のため脚全体はPARTIAL（新規F85）；脚3回帰PARTIAL（cradle検証ビルドのdeny／LAN-NAT／port-forward／nat1to1とkernel port-forward／nat1to1はPASSで未変換egressなし。bridgeは未割当状態から入る遷移でmember L2 v4・transit v4がブラックホール（新規F84）、multilink steering＋wanNatEnabled併用ではLAN送信元のまま未変換egressし応答が配送されず不成立（新規F86、wanNat offでは成立））；脚4 multilink rules→空遷移プローブはクリーン（apply 200、ml ACL残留なし、ping回復）。F84：cradle bridgeへWAN-B未割当（link DOWN）状態から入るとbridge memberにcradle_tc/cradle_egress/XDPが付着しmember L2 v4・transit v4がブラックホールになった（ARP解決、v6/SVI成立、apply 200）。割当状態から入ると成立し、zebra-rs再起動＋applyで回復——収束が遷移履歴依存。パッチ231で修正済み（bridge memberはebpf無効を明示描画）、実機再検証待ち。F85：VPP系outbound deny ACLが生成されるがLANへ適用されずdeny対象iperfが489 Mbit/sで成立した（fw-default-allowの後続適用がインタフェースのinput ACLリストを置換）。パッチ230で修正済み（インタフェース毎単一チェーンACL、inboundも同型）、実機再検証待ち。F86：AF-XDP multilink steering＋wanNatEnabled併用でsteered egressがLAN送信元のまま未変換で出て応答が配送されず不成立だった（apply 200、開示noteなし。steeredパケットがDPO impositionでNAT44 in2outより前にfeature arcを離れるため）。パッチ232で修正済み（NAT44 output-feature変換＋fwabf arc順序固定）、実機再検証待ち。ガード解除の材料は揃った（漏れ窓0件、F83実機解消、cradle検証ビルドでdeny/LAN-NAT/port-forward/nat1to1の定常執行と撤回が成立し未変換egressなし）が、ガードは解除していない：ガード解除とedgeAccess他WAN意味論は本人判断でここでは決めず、F84をその束に含めるかも同じ判断に含む。tunnel/IKEv2ガードは維持する。VM cleanup完了、configVersion 1775、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。
第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。
第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。
第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。
第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。
第46弾（2027-01-01、KVMラボ、パッチ248〜249到達・触れたファイルのblob一致をorigin/main afa84f4で確認。KVMラボであり従来VM第45弾本体の代替ではなく、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残ります）は脚0〜5を判定どおり格上げなしで実施しました。脚0 LAN-NAT単独（peer返信経路assert入り）PASS、F91解消を実機確認（apply→再apply→撤回→再apply全て200、identity mappingとloopback rx FIB forwarding、ping両方向5/5（mapped宛inbound含む）、iperf outbound約1.67Gbit/s・inbound約2.22Gbit/s、変換egress捕捉、LAN-src漏れ0。wanNat=falseと重ならないmapped prefixでも成立し、撤回後残留なし）。脚1 LAN-NAT＋multilink FAIL（priority/swapともapply 200、変換egressと返信をpeerで捕捉したがping 0/5・iperf双方向不達、返信がdst LAN宛のままWANへ再egressしてループ。切り分けプローブでmultilinkポリシー単独（wanNat=false、LAN-NATなし）でも再現し、F91でもF88でもありません。F88はmultilink＋wanNat形状の別観測として分離）。脚2 nat1to1回帰・重なり形状PARTIAL（nat1to1 wanNat有効でinbound/outbound ping 5/5・iperf成立、撤回挙動も正常でF90 identity抑制は壊れていません。重なり形状ではnat1 inboundは成立する一方、nat1 inbound ACLのdeny-all tailがLAN-NAT返信を落とす併用意味論の残件で、番号付けしません）。脚3 QoS policing区別・EF PASS（EFマーキングtos 0xb8をワイヤで観測、逆方向iperf 9.78Mbit/s（設定10Mbps近傍）でviolateカウンタ増加、順方向約1.60Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、policer_input -2再発なし、撤回後残留なし）。脚4 cradleガードPASS（tunnel VXLAN／IKEv2形状ともF77／F78のfail-closed名指し拒否、configVersion不変、平文・LAN-src egressなし。他5形状も全て名指し502。別観測として番号付けせず記録：cradle DIA applyがdestination空表示のIPv6 static routeで502、未割当IF残留XDPは合格条件外で継続）。脚5 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL・mapped FIB残留なし、AF-XDP復帰、管理経路無事、最終configVersion 72、秘密混入なし）。脚1の機構はF92と番号付けしました（製品欠陥、コードと失敗プローブで機構確定：multilinkのIF inventoryにWAN分類を記録する経路が無く、classify_interfaceの呼び出しが存在せず、lcp create／multilink link行の既定で全WANがLANと分類されたため、lan-rxポリシーがWAN ingressにもattachされ、分類prefixに一致する返信がWANへ再steeringされました。kernel形式の無制限to-prefix ip ruleも同型で、cradleのstatic route形式は同型ではありません）。パッチ250でplanの型付き物理IF記録から分類し、kernel steering ruleをingress IF毎に制限します。実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

## 検証境界

3つの水準を、本プロジェクトでは常に分けて扱います。

- **開発環境（サンドボックス）**：全クレートの単体／契約／
  フィクスチャテスト、変換層のプラン形状、抽出した VPP
  26.06 とピン版数 27.02 daily に対するプラグインのビルドと
  ライブ制御プレーン確認（バイナリ API 往復、full-sync／
  no-op／revoke サイクル、カウンタはゼロ）、FRR 構文受理
  （`vtysh -C`）、コンテナ内での zebra-rs 静的経路適用＋
  読み戻し、agent↔Node backend のライブ相互接続。
  サンドボックスには `cap_net_admin`／tap／DPDK が無いため、
  実転送を要するものは原理的に検証できません——それが
  次の2水準が存在する理由であり、見落としではありません。
- **本人の VM**（VirtualBox、Ubuntu 26.04、2026-12-05 から）：
  DPDK・kernel・AF-XDP 各選択の Edge Ansible 収束（各々
  再実行で冪等）、ピン版数 VPP＋FRR 稼働、backend＋
  PostgreSQL＋agent の登録と適用、デバイストークンの実
  ローテーション、そして単一 VM netns 版（ランブック
  第12節：クライアント／対向は namespace、veth ラボ
  インタフェース、FRR 制御プレーン、管理ワークフロー）で
  kernel プレーン（第3弾）と VPP+AF-XDP プレーン
  （第5〜第7弾）の転送・NAT・firewall・IPv6・トンネル、
  kernel LAN-NAT 1:1 トラフィック（第9弾、統一保存形式）、
  状態手術なしの AF-XDP⇔kernel プレーン切替双方向
  （第9弾）、AF-XDP LAN-NAT 1:1 と kernel tc HTB QoS
  トラフィック（第10弾）およびその逆向き policer
  （第11弾、F37）、strongSwan IKEv2 PSK 脚
  （第12弾、P6-13a PASS、F38/F40 実機確認）、AF-XDP QoS
  マーキング／policing の実トラフィック（第14弾、
  P6-07b PASS、F43 実機解消確認：DSCP EF/AF11 ワイヤ、
  ECN 保持、policing 区別、arc 順序読み戻し、撤回・
  再適用クリーン）、および VPP ikev2 トンネル脚（第15弾、
  P6-13e PASS、F45 実機解消確認：トンネル ping/iperf
  双方向、ESP encrypt 7,181／decrypt 81,585、crypto
  error 0、ip4-local 未知プロトコル増加なし、gre0 rx
  増加、対向解決、2回目 apply 冪等、撤回クリーン・DIA
  復旧）、FRR 話題一式（第17弾 P6-11a kernel PASS。
  第18弾：P6-11b AF-XDP はその証拠で PASS（F47/F48 実機確認、
  明示 `wanNatEnabled=True` 下の逆向き開始 ping は原典 NAT
  意味論として受容・N/A、本人決定2026-12-21）、P6-11d PASS、
  trace P6-16a は F49 プローブ後の ping レート受入で PASS
  （2026-12-21、高レート AF-XDP 捕捉は保証外））、
  strongSwan IKEv2 証明書脚（第20弾、P6-13b kernel PASS、
  F50 実機解消確認。ED-02a.1 の単一VM残件は閉じた）、
  AF-XDP multilink 中核脚の第20弾 FAIL（F52）と第21弾
  再検証 PASS（F52・F54 実機解消確認。carrier-down は
  パッチ172〜173前で不成立を観測。ED-02b.2／ML-01a
  閉鎖は主張せず）、carrier timed 脚の第22弾 PASS
  （P6-09b：中断1.03秒・欠落4発、failback 約3秒。
  ED-02b.2／ML-01a 閉鎖は依然主張せず）、品質
  再選択・load-balancing・override 脚の第23弾 PASS
  と IPv6 multilink の F57 FAIL（policy6 全
  fallback、素の routing のみ）・kernel multilink
  脚の F58／F59 FAIL（初回 apply の未存在 table、
  ECMP argv。パッチ179でコード修正済み・実機待ち、
  carrier timed 未測定。ED-02b.2／ML-01a と
  ED-02b.1 は閉じていない）と VPP
  再起動脚の第20弾（F53）・第21弾（F55：約38秒収束、
  初回 apply は backend 10秒 job タイムアウトで502。
  パッチ171で修正済み）・第22弾（F56：F51/F53/F55
  消滅、初回 apply 36.0秒で F44 linux-cp 読み戻しの
  名前付き502、watchdog restore と2回目 apply は
  即収束。パッチ175で修正済み・再検証第23弾待ち）・
  第23弾（F56 継続：パッチ175の再投入2回が発火
  しても経路は載らず35.8秒で502・configVersion
  不変、後の apply は200で交通復旧。根本原因は
  pair 存在前の lcp-sync と tap アドレス同期欠落と
  証明済み、パッチ177でコード修正済み・実機
  再検証は第24弾待ち）
  PARTIAL、
  virtio NIC での DPDK vfio バインドと
  再起動永続化（リンク基準はラボで未達）。これは VM／veth
  媒体であり、管理ワークフローと転送経路の証明であって、
  実 NIC 挙動・DPDK 転送・性能の証明ではありません。
- **多 VM 構成／実機待ち（Phase 6 残り）**：DPDK の
  転送・NAT・トンネル実トラフィック、cradle 転送と操舵、
  全プレーンの multilink 転送・強制方向・品質駆動の
  再選択・キャリア断フェイルオーバー（AF-XDP 中核は
  第21弾 PASS、carrier timed 脚も第22弾 PASS、品質
  再選択・load-balancing・override も第23弾 PASS。
  IPv6 steering（F57、設計判断）と kernel 脚
  （F58／F59、コード修正済み・実機待ち）が残る）、
  VPP⇔VPP 証明書交渉と
  証明書再配布の完全証明（ED-02a.1 の多VM残件。kernel
  P6-13b 脚は第20弾で合格）と DPDK 形式の
  VPP ikev2 脚 P6-13d、
  実 NIC での DPDK PMD
  バインド、zebra-rs の
  OSPF/BGP/ポリシー読み戻しと apt リポジトリ導入、
  プラグインのスループット（単一グローバル mutex、ML-04
  は multilink トラフィックが存在するまで未計測）、実
  Docker/ntopng、
  両端管理運用、
  ハイブリッドプレーンの
  ライブ HTB シェーピング、撤回／再起動永続化、対象
  ハードウェア性能（ED-18a.3–a.5、ランブック P6-22——VM
  性能数値は性能脚を合格させません）。これは ED-02 とその
  サブ項目（話題毎に kernel / VPP+AF-XDP / VPP+DPDK / cradle）
  であり、データプレーンの本番主張はこれに掛かっています。
  主張はサブ項目毎に1つずつ動き、隣接プレーンからの外挿では
  決して動きません。

## 既知の制限

[open-items.ja.md](open-items.ja.md)（未決の親項目21件。必須
変種のサブ項目は各親の下で追跡し、件数には加えません）の
利用者向け部分集合です。ここに無くてあちらにあるものは、
手続きや提案の帳簿です。

- **本番検証済みのデータプレーンが無い**（ED-02/ML-01）：
  kernel と AF-XDP の転送・NAT・IPv6・トンネル、両変種の
  LAN-NAT 1:1、kernel tc HTB QoS（逆向き policer 含む）、
  strongSwan IKEv2 PSK・証明書脚、AF-XDP QoS マーキング／
  policing、VPP ikev2 ESP 脚は単一 VM netns 版でのみ
  検証済みで（第9〜第27弾）、DPDK トラフィックと cradle IPv6 は未検証です
  （cradle IPv4 は第27弾で PASS）。上記の検証境界を参照。これが最も重い
  制限です。
- **WAN デフォルト経路候補は静的中核が実機検証済み、
  作動の残件は未検証**（F60／F61〜F75、第25〜第33弾）：
  gateway／gateway6、DHCP／RA／
  NetworkManager 学習、運用者デフォルトが metric で
  転送 FIB 内のみで競合し、ホスト管理デフォルト経路は
  奪いません。cradle は勝利グループのみ描画し、同一
  link-local nexthop は畳まれます（zebra-rs は nexthop
  をアドレスでキー化し interface leaf がありません）。
  候補デフォルトは OSPF／BGP へ再配布されません。
  DHCP／RA 取得はホスト所有のままです（agent はホスト
  main table から学習して再描画します）。link-monitor
  判定は probe が WAN ホスト netdev に束縛できる場合
  のみ作動します。PPPoE は候補を導出しません
  （サブシステム無し）。第25〜第27弾で AF-XDP
  静的候補中核、carrier／monitor 作動、kernel
  未存在 table 初回 apply、RA／DHCP 学習、
  Tunnel デフォルト、プレーン切替残留は PASSし、
  cradle IPv4 交通も `fwd` VRF で PASSしました
  （第27弾、約489 Mbit/s）が、冷状態 IPv6 は
  第27弾に続き第28弾でも F68 継続で FAILしました
  （IPv4 PASS、管理デフォルト不変）。パッチ199の
  tc flower punt フィルタは描画されますが
  cradle の tcx ingress attach の後ろにあり NS に
  届きません（pref1 カウンタは NS 12発で不増、
  WAN 放出・NA なし。一致条件ではなく順序の
  問題で、bpftool による確定は未取得）。第28弾の
  脚3・4は停止条件で未実施で、新規 F69
  （2回目以降の apply が全て ingress／clsact の
  tc teardown 名前不一致で502、撤回含む。
  パッチ201でコード修正済み）も出ました。
  直接 deb フォールバックは未実施、実機再検証は第33弾で実施し、残件は第34弾メンバー間L2脚で証明済み（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（本人決定2026-12-26：switch意味論受容、メンバー隔離は実装しない）（第33弾：脚1 F74 PARTIAL、transit中核は実機成立——SVI echo・client1⇔client2 transit IPv4／IPv6双方向全て5/5（撤回・再apply後も）、iperf約338／296 Mbit/s sender SUM、WAN-A L3 hopでTTL／hlim減衰、パッチ214 datapath実効はtransit中核について証明済み——も、LAN ARP request 1件・NS 1件がもう一方のbridgeメンバー（wan-b）へfloodし「LAN ARP／NS漏れなし」条件未達。脚2 MLD PARTIAL／未証明、広窓（join・query注入・遅延待ち）でもkernel生成report捕捉なし、crafted reportはLAN捕捉・WAN放出なしの補充のみ。脚3 RA PARTIAL／未証明、形状内にRA daemon不在、RSはLAN捕捉・RA応答なし・WAN放出なし。脚4直接deb未実施、apt候補がピンと一致しフォールバック経路を通っていない。脚5 F75 VLANは制限記録のみで再検証脚なし。VM cleanup完了configVersion 1129。漏れコピーはpunt後kernel bridge floodingと判定（確定に近い。cradle XDPはplain bridge BUMをfloodせずピン留め逆アセンブルで確定、TC l2_switchへはpuntのTCX_PASSがtcx chainを終了させるため到達しない）。BUMを全メンバーへfloodするのはVPP bridge domain・cradle L2_MEMBERS・kernel bridge三面共通のswitch意味論であり、漏れなし条件はswitch意味論では原理的に満たせず、メンバー隔離は原典・VPP形からの意味論変更であり、本人決定（2026-12-26）でswitch意味論として受容しメンバー隔離は実装せず、F74残件は第34弾メンバー間L2脚で証明済みです（脚1メンバー間L2 PASS・脚2機構直接証明PASS、脚3 MLD／RA未証明、脚4直接deb未実施、脚5 F75制限のみ、新規欠陥なし、configVersion 1171。F74は第32弾SVI・第33弾transit中核・第34弾メンバー間L2＋機構証明で閉鎖し、MLD／RA未証明とF75制限は分離して残し、閉じる親なし・未決親21件不変）（datapath変更なし）。第33弾のホスト発BUM非漏れ1件は第34弾で再現せず、ホスト発BUMは両メンバーへ到達しました。F75は制限明記のみで修正未着手、VLAN本実装時判断）です。zebra-rs では
  BGP 再配布は `connected` 描画のため、FRR 形式と
  違い kernel 経路は再配布されません（F63）。
- **配布は tarball のみ**：タグ付きリリースは管理
  （backend＋frontend バンドル）とエッジ（agent）の tarball
  （`x86_64-unknown-linux-gnu`、glibc 下限 2.39）を
  `SHA256SUMS` とビルド来歴アテステーション付きで公開し、
  手動／Ansible 導入経路へ入ります。インストール媒体・
  仮想アプライアンスイメージはまだ無く（OP-07、縮小）、
  ベアメタル経路は提供済みだが実機未検証（OP-08、縮小）、
  デバイスのソフトウェア更新
  機構なし（OP-09）、reflexion 自体のデプロイ先は未決定
  （OP-01）。リリースワークフローは GitHub 上で未実行です。
- **VPP はピン留めした daily ビルド**で、27.02 正式後に
  `fdio/2702` へ移ります（OP-05）。
- **プレーン間の非対称**は上表のとおり：cradle に multilink
  操舵なし（ED-08）、`vpp-dpdk`／`vpp-af-xdp` の outbound QoS
  スケジューリングは開示のみで未適用、ハイブリッド
  `vpp-dpdk-afpacket-wan` では実装済みだが実機未検証で、
  カーネル経路 WAN 上限は未計測（ED-18a.3–a.5）、multilink の
  CLI トランスポートはピン版数ビルドで ACL 作成・統計
  リセット不可（ML-06）。
- **LTE/WiFi は決定によりカーネル委任**：agent はモデム
  ツールを持ちません（ModemManager/QMI/AT なし、SIM/APN
  制御なし）。`add-lte` にはその方針自体を回答します。
  カーネル所有インタフェース向け NetworkManager チャネルは
  許容され、具体的な必要が生じた時点の項目として登録済み
  です（AG-11）。
- **原典挙動からの意識的・記録済みの逸脱**：接続回復
  ウォッチドッグは前回適用済み設定へのロールバックのみ
  （netplan/autosense/再起動の段なし）。ヒーリングは
  opt-in の agent 側エンジンで、原典が AI と呼ぶ backend
  閾値自動化ではなく、ヒーリング状態は backend の統計変換が
  保持しないため接続性ダッシュボードに現れません。組織作成は
  fork の notifications シードを再現しません。IPv6 multilink と
  ポリシー毎品質オーバーライドは原典に無い拡張です。
- **SQLite 単体形態の上限**：開発 VM で統計取り込み500台まで
  実測し、運用者読み取り混合負荷は250〜500台の間で飽和します。
  500台超は未実測で、PostgreSQL が明示された経路です
  （[sqlite-standalone.ja.md](sqlite-standalone.ja.md)）。
- **未検証の運用面**：実キーでのライブ captcha（BE-01）、
  Edge Ansible teardown のライブ実行（OP-04）、aikonlee 参照
  Ansible の 26.04 通し実行（OP-03）、VPP パケットトレースと
  zebra-rs BGP のライブデバイス読み取り verb（AG-09）。
