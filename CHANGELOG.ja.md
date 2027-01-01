<!-- SPDX-License-Identifier: Apache-2.0 -->

# 変更履歴

reflexion の注目すべき変更はすべてこのファイルに記録します。
英語版 `CHANGELOG.md` が正本で、本書はその日本語版です。

形式は [Keep a Changelog](https://keepachangelog.com/ja/1.1.0/)
に従い、版数は [Semantic Versioning](https://semver.org/lang/ja/)
の pre-1.0 規則（[docs/compatibility.ja.md](docs/compatibility.ja.md)
のバージョニング節）に従います。要点：スタック全体
（backend、frontend、api-client、agent、VPP プラグイン）は
1つの版数を持ち一緒にリリースされ、`0.x` の間は `MINOR` が
機能追加（破壊的変更を含みうる）、`PATCH` が修正のみです。
相手に提示する flexiWAN 互換版数（`6.5.1`）と golden master
リビジョン（`6.5.1-reflexion.N`）は別の数字で、同文書に
定義があります。変更履歴の項目は、変わった時に3つとも
明記します。

## 項目の追加方法

- 利用者・運用者が観測できる変更——機能、挙動変更、バグ修正、
  削除・非推奨化された表面、コンポーネントのピン変更、互換性
  主張の変更——は、その変更を行うパッチの中で
  `## [Unreleased]` の下に、`Added` / `Changed` / `Deprecated` /
  `Removed` / `Fixed` / `Security` に分けて1行追加します。
  観測可能な影響の無い内部リファクタは不要です。
- 項目は意図ではなく事実を書きます：何が、どのコンポーネントで
  変わったか。検証水準が読み手の想定より低い場合はそれも
  （例：「描画検証済み、ライブトラフィックは未」）。
  「できていないこと」の記録は未決事項登録簿
  （`docs/open-items.md`）が担い、変更履歴はそれを複製
  しません。ただしリリース項目は、出荷時点の登録簿状態へ
  リンクします。
- リリース時には `[Unreleased]` を `## [X.Y.Z] - YYYY-MM-DD` に
  変え、その上に新しい空の `[Unreleased]` を開きます。
  リリース項目は追加で、flexiWAN 互換版数と golden master
  リビジョン、ピン留めコンポーネント版数（VPP、FRR、zebra-rs、
  cradle-rs、データベース形態——`docs/compatibility.md` の表を
  合わせて更新）、アップグレード／移行手順、前リリースから
  変わった既知の制限を明記します。git タグは `vX.Y.Z` です。

## [Unreleased]

reflexion のリリースはまだ切られていません。全クレートの
版数は `0.1.0` で、タグを打った時点でこれが初回リリース
版数になります。以下は 2026-12-11 時点の実装状態で、初回
リリース項目の事実上の土台として記録するものです。検証境界が
全体を通じて重要です：管理プレーンと agent の制御経路は
実地に動かしていますが、エッジの実トラフィック転送は
Phase 6 の作業で未実施です（未決事項 ED-02）。この状態の
マトリクス形式は [docs/compatibility.ja.md](docs/compatibility.ja.md)、
未決の全件は `docs/open-items.ja.md` を参照してください。

### Added

- **cradle tcx punt部品（未配線）**（finding
  F68／F74、未決事項 ED-02）：小型SCHED_CLS eBPF
  プログラム`reflexion_punt`（事前コンパイル済み
  オブジェクトをコミット・埋め込み、
  `scripts/build-cradle-punt.sh`で再生成／
  `--check`、MIT OR GPL-2.0-or-later）とaya 0.16
  loader／lifecycleモジュール（`cradlepunt`：
  `PuntOps` seam、link fd保持、bpffs pin不使用、
  kernel >= 6.6ゲート、`query_tcx`順序検証と
  再attach修復、外国punt拒否）を追加しました。
  predicateは第30弾で実機証明済みのpunt5（IPv6
  multicast／link-local／NS・NA、IPv4 multicast／
  limited broadcast）にL2 broadcast、ARP、単一／
  QinQ VLAN parse、SVI／port／VLAN unicast向け
  ローカルアドレスmapを加えたものです。まだ
  何もattachしません（配線は次パッチ）。map／
  QinQ／lifecycle部はunit／object parse検証のみで
  実機未証明です。閉じる項目はなく未決親21件
  不変です。

- **WAN デフォルト経路候補モデル**（発見事項 F60、
  未決事項 ED-02。2026-12-25 本人方針：IPv4 は原典
  互換、IPv6 も同じポリシー）：gateway／gateway6、
  DHCP／RA／NetworkManager 学習、運用者デフォルト
  経路（トンネルデフォルト含む）が共通インタフェース
  metric で転送 FIB 内のみで競合します（VPP は
  preference 順位の直接 FIB path、kernel は転送用
  table 199、cradle は zebra-rs 勝利グループ metric）。
  carrier 除外と原典の 2,000,000,000 link-monitor
  ウォーターマークは runtime overlay と sync engine
  再収束で反映し、ホスト管理デフォルト経路は奪い
  ません。metric は保存時・apply 時に
  `0 <= metric < 2,000,000,000` を検証し、frontend
  で編集できます。第25弾（2026-12-25）で AF-XDP
  静的候補中核は PASSし、carrier／monitor・kernel・
  cradle・学習の残件は下記 F61〜F64 として、実機
  再検証は第26弾待ちです。閉じる項目はなく未決親
  21件不変です。
- **`gateway6` インタフェースフィールド、第1段階**
  （発見事項 F57、未決事項 ED-02。2026-12-24 本人
  決定、選択肢A）：WAN インタフェースに任意の
  `gateway6`（素の IPv6 リテラル、link-local 可、
  prefix・zone 不可）を、原典の単一 `gateway` の
  隣に持てるようになりました。原典 agent・管理・
  golden master のいずれにも無いフィールドのため、
  golden master を超える意図的な拡張として
  `docs/api-client-coverage.md` に記録しています。
  任意フィールドで既存文書には無いため、既存データ
  とクライアントに影響はありません。対の規則は
  デバイス保存時に強制します：`gateway6` には
  有効な `addr6` と WAN type が必要で（type 空は
  WAN と推論）、`gateway6` 無しの `addr6` は従来
  どおり有効です。本段階は backend 保存・検証と
  api-client モデルのみで、syncgen 送出・frontend
  入力・agent プレーンは後続です。IPv6 steering は
  まだ動きません。閉じる項目は無く、未決親は21件
  のままです。

- **`gateway6` の syncgen 送出と frontend 入力**
  （発見事項 F57、未決事項 ED-02）：apply 生成が、
  `gateway6` を設定した WAN インタフェースの
  `add-interface` パラメータに正規化した素の IPv6
  リテラルを、`addr6` CIDR と同じ DIA ラベルと
  並べて運ぶようになりました。未設定時はキー自体
  が無く既存の構成セットは不変で、対を欠く保存値
  は生成時に名指しで失敗します。デバイス詳細画面
  にインタフェース毎の gateway6 入力を追加しました
  （空で消去、対の規則は backend が判定）。agent は
  まだこのキーを消費しない（第2段階）ため IPv6
  steering はパッチ178の note 付きで fallback の
  ままで、閉じる項目は無く未決親は21件のままです。

- **`gateway6` agent 描画、第2段階（translator）**
  （発見事項 F57、未決事項 ED-02）：agent が第1段階の
  `gateway6` 境界フィールドを消費するようになり
  ました。ラベル付き WAN インタフェースは IPv4
  リンクの隣に IPv6 multilink リンクを1本描画します
  ——同じラベル、同じインタフェース、`gateway6`
  経由、family 化したリンクキー `{dev_id}#v6`——
  全データプレーン（VPP AF-XDP/DPDK と ED-18a
  af-packet ハイブリッド、kernel、cradle）で描画し、
  あわせて gateway6 インタフェース毎にホスト
  インタフェースへ束縛した派生 `::/0` デフォルト
  静的経路を1本描画します（FRR `ipv6 route`、
  zebra-rs ipv6 静的リストは prefix でグループ化。
  セット内に運用者の `::/0` があればそちらが
  デフォルトを所有します）。v6-only WAN（IPv4
  gateway・アドレス・DHCP 無し）は `#v6` リンク
  のみ描画します。パッチ178の監査は新しいリンク行を
  読むため、ラベルの背後に v6 リンクがある IPv6
  ルールはもう note されず、`gateway6` 無しの
  `addr6` は note のままです。不正・対を欠く
  `gateway6` はインタフェース名指しで失敗し、
  switch メンバ・kernel-owned・Edge Loopback 形は
  note して skip します。FRR の IPv6 静的経路は
  `ipv6 route` 形になり（否定・preflight・FIB
  読み戻しは両形を解析）、zebra-rs 静的経路は
  family 毎に描画します。family 毎の品質 feed は
  後続パッチです。実機検証は第24弾待ちで、閉じる
  項目は無く未決親は21件のままです。

- **ml-core と fwabf プラグインの family 毎
  multilink 品質**（発見事項 F57、未決事項 ED-02）：
  品質を family 毎に feed・判定するようになりました
  ——dual-stack インタフェースの IPv4 と IPv6 の
  gateway は別々の probe 対象のため、一方の family の
  loss が他方の family のリンクを不適格にしません
  （従来は両 family の monitor がインタフェース毎の
  1スロットを上書きし合っていました）。プラグインに
  追加形の `fwabf_quality6_set` バイナリメッセージと
  `fwabf quality ip6` CLI 形を追加し、既存メッセージ
  のレイアウトは不変です。ピン留め VPP 27.02 で
  プローブ済み：CLI・バイナリAPI の quality6
  set/再set、link-local next hop の link6 add/再add、
  label6 dump、link6 delete（再delete は従来どおり
  retval -73）。agent の monitor/kernel/cradle feed は
  次パッチです。実機脚は第24弾待ちで、閉じる項目は
  無く未決親は21件のままです。

- **agent の family 毎の品質 feed・probe・usable**
  （発見事項 F57、未決事項 ED-02）：品質 monitor は
  dual-stack WAN の `gateway6` を独立した対象
  （`{dev_id}#v6`）として probe し、family 毎の
  スロットへ feed します。link-local な `gateway6`
  はインタフェース scope 付きで probe され
  （kernel 系プレーンではカーネル名、VPP 系では
  適用済みプランから解決した linux-cp ホスト名）、
  scope が解決できない場合は別インタフェースの
  gateway を推測せず loss として扱います。
  kernel/cradle の品質は（インタフェース, family）
  毎にキー化され（永続化済み IPv4 サンプルは従来の
  インタフェース名キーのまま）、usable はリンク
  キー毎のため、IPv4 next hop 不明が同一
  インタフェースの IPv6 リンクを cradle で不適格に
  することはなくなりました（逆も同様）。AF-XDP の
  carrier feed はインタフェース毎に1つで、両 family
  のリンクが共有します。cradle では、nexthop が
  gateway6 派生 default エントリの部分集合である
  `::/0` steering 選択がそのエントリを置換します
  （ルールを撤回すれば派生エントリが復帰）。
  別 gateway 経由の運用者 `::/0` は従来どおり
  名指しで拒否されます。実機脚は第24弾待ちで、
  閉じる項目は無く未決親は21件のままです。

- **F57 `gateway6` IPv6 DIA steering 実装済み、
  実機脚待ち**（未決事項 ED-02）：第2段階
  （パッチ183〜185）で、第1段階の backend／frontend
  フィールドの上に agent プレーンを完成させました。
  登録簿と互換マトリクスに設計、ピン留め VPP
  プローブ証拠、第24弾実機脚を記録しています。
  閉じる項目は無く未決親は21件のままです。

### Changed

- **QoS policer-input未attach detach**（発見事項F90、
  未決事項ED-02、パッチ245）：第43弾脚1で、QoSの
  有効化・再apply・撤回がwanNat併用・単独とも
  `policer_input` retval -2で502になり、policerが
  未attachのまま残留しDSCPマーキングも出ない形が
  確定しました（クラッシュなし）。ピン留めVPP
  プローブで機構を証明済みです。detachは
  インタフェースにpolicer-input feature configが
  全く無い（未attach）とき-2、configが存在して
  初めて-73を返すため、パッチ239の
  detach-before-attachが初回applyを詰まらせ、
  attachが着地しないまま以降全てが詰まっていました。
  Delete意図の-2を成功として分類します（detach
  箇所のindexは全てdumpで証明済みで、続くattachは
  誤ったindexで依然-2失敗します）。同型の
  `qos_mark` disable -54（未マーキング、部分apply
  のteardown）も併せて分類します。classify detachは
  既に分類済みの-65でした。実機再検証は第44弾待ち、
  合格主張なし、未決親21件不変。
- **Edge Ansibleが全プレーンでbpftoolを導入**
  （発見事項F90、未決事項ED-02、パッチ244）：XDP残留の
  link force-detach（パッチ243）によりbpftoolが実行時
  依存になるため、playbookはUbuntu 26.04の`bpftool`
  パッケージを無条件に導入します
  （`bpftool_packages`）。teardownでは残します
  （運用者が独立に所有しうる汎用診断ツールのため）。
  検証は`scripts/test-bpftool-ansible.sh`
  （構文と静的形状）までで、実機プレーン切替での
  detachは第43弾再開待ち、合格主張はありません。
- **bpf_link経由のXDP残留detach**（発見事項F90、
  未決事項ED-02、パッチ243）：第43弾脚0で、パッチ240の
  detachではVPPのAF-XDPプログラムを外せないことが
  確定しました。プログラムは`bpf_link`に保持されて
  いるため`ip link set dev <name> xdp off`は
  `Can't replace active BPF XDP link`で拒否され、
  kernel/cradleの全applyが502で詰まりました（連続10回。
  ガード自体はPASS、脚1以降は未実施）。この拒否形状
  のときだけlinkのforce-detachへ回します。agentは
  `bpftool -j link show`を一覧し、対象plan port上の
  `type:"xdp"` linkだけを選び（管理・`lo`・
  `tailscale0`は不触、同一netdev上のtcx linkは対象外）、
  linkごとに`bpftool link detach id <n>`を実行し、
  `ip -details`読み戻しで検証します。bpftool不在、
  一覧の解析不能、一致linkなし、detach拒否はいずれも
  名指しapply失敗のままです。実機再検証待ちで合格
  主張はなく、未決親21件不変です。
- **nat1to1 identity抑制とedgeAccess identity描画**
  （発見事項F90、未決事項ED-02、パッチ241）：第42弾の
  nat1to1はWAN NAT有効時にinboundが拒否され、無効時は
  成立しました。ピン留めVPPプローブで、VPPは外部
  アドレスごとにaddress-only mappingを1つだけ保持し、
  F46のWAN identity mappingがnat1to1 static mappingを
  無言で覆っていたことが分かりました。identity
  （WAN・LAN-NAT両形）はnat1to1 externalの傍では
  note付きで抑制され、port-forwardのproto/port
  mappingは共存のままです。edgeAccess permitは原典
  agentのinterface/protocol/portごとのNAT44 identity
  mappingも描画するようになりました（protocols不在は
  tcp+udp既定、ポート範囲展開、output registration
  確保。denyは描画なし）。ACL自体はプローブで一致が
  証明済みのため、これは原典parity不足であり実機
  機構の証明ではありません。実機再検証は第43弾待ちで、
  合格主張はなく未決親21件不変、edgeAccess他WAN
  意味論は未決定です。
- **name-bookプレーン切替変換とXDP残留detach**
  （発見事項F90、未決事項ED-02、パッチ240）：第42弾の
  プレーン切替は2通りに詰まりました。cradle/kernel形式の
  name-book記録（`p6-wan-a`）がAF-XDP起動時にdropされ、
  placeholder解決で全applyが `lcp create` unknown input
  で失敗し、手作業手術まで回復しませんでした。記録は
  他プレーン形式で証明された唯一の対応名（VPP dumpの
  `p6-wan-a/1`、ホストinventoryの `p6-wan-a`）へ変換
  され、曖昧・不在の場合はF29 dropのままです。また
  VPPのXDP driverプログラムがAF-XDP→kernel/cradle切替
  後も残留し、200 applyの裏で交通をブラックホール
  していました。kernel/cradle applyは毎回、planポート
  （管理・`lo`・`tailscale0` は触らない）で
  `ip -details` が報告するmodeをdetachし読み戻しで
  検証し、残留すれば名指しで失敗します。実機再検証は
  第43弾待ちで、合格主張はなく未決親21件不変です。
- **QoS policer-input の attach 前 detach**（発見事項
  F90、未決事項 ED-02、パッチ239）：第42弾でQoS撤回時の
  VPP SIGSEGV（`policer_plugin.so`）がクリーンなapply後
  でも3回再現しました。機構はピン留めVPP 27.02への
  プローブで確定しました：`policer_input` のapplyは
  冪等ではなく、収束再applyの2回目のattachがfeature
  設定を重複させ、1回のdetachで陳腐化した設定項目の下
  のpolicerが削除され、次のパケットで
  `policer_input_node` が落ちます。2回目のdetachは
  -73を返し重複状態は治らないため、QoS applyは毎回
  attach前にdetachし、前回applyや前agentプロセスが
  残した状態によらずbindingを1つに正規化します。
  同型の再主張も同じ方法でプローブしました（qos mark
  enable 2回、policer-classify attach 2回：クラッシュ
  なし）。classify attachは読み戻しで証明済みの
  bindingを再追加しません。実機再検証は第43弾待ちで、
  合格主張はなく未決親21件不変です。
- **QoS/appid部分適用記録とname-book dataplane刻印**
  （欠陥F90、未決事項ED-02、パッチ237）：第41弾では
  QoS撤回後のpingでVPPが`policer_plugin.so`で
  SIGSEGVした（2回再現。クラッシュ機構自体は未証明
  で、推測修正は主張しない）。続くwatchdog復旧は
  再起動直後VPPの空dumpに対してname-bookの`pci:`
  記録を脱落させ、復旧applyが全て詰まった。コード
  側で確定できる部分を修正した：QoS記録は投入前に
  書き、部分適用で付着したpolicerを撤回収束が
  到達できるようにした。appid記録はtakeではなく
  cloneし、失敗した再構築でも表／policerを名指し
  する記録を再試行と撤回のために残す。dscp-mark
  ルールはclassify detach／削除の前に消し、陳腐化
  したclassify bindingは同名policer再作成の前に
  detachする。撤回はインタフェースdump失敗（名指し
  失敗、記録保持）と不在証明を区別し、参照中かも
  しれないpolicer／表を削除しない。name-book記録は
  証明されたdataplaneを持ち、同dataplane記録は空／
  不完全dumpでも残り、他dataplane記録はF29残留として
  脱落し、旧記録は証拠が揃った場合のみ脱落する。
  実機再検証待ち（第42弾、QoS撤回とVPP再起動復旧を
  policer／classify／mark捕捉付きで）。SIGSEGV機構は
  未証明のまま、合格主張なし、ガード不変、未決親
  21件不変。

- **NAT44 output読み戻しがcursorを送るよう修正**
  （欠陥F89、未決事項ED-02、パッチ236）：output追加の
  -81を判定する`nat44_ed_output_interface_get`読み戻し
  （パッチ234）は空のbodyを送っていたが、ピン留めAPI
  定義は`{u32 cursor}`を持ち、ピン留めVPPは切り捨て
  メッセージを記録して何も返さなかったため、登録済み
  と判定できずWAN NAT形状の収束再applyが全て502で
  詰まった（第41弾）。読み戻しはcursor 0を送り、0
  （空表）でも`u32::MAX`（終端、いずれもピン留めVPP
  で実測）でもない応答cursorを継続として追い、進ま
  ない応答cursorはループや切り捨てではなく名指し
  エラーにする。同型面監査：他のdump/get呼び出しは
  全てピン留め定義（またはreflexionプラグイン定義）
  と照合し、`sw_interface_dump`は定義どおりの字段を
  送り、ikev2／fib-source／af-packetとfwabf／lannat／
  dscp-mark／local-controlのdumpは字段なしが定義
  どおりで、欠落はこのgetのみだった。実機再検証待ち
  （第42弾）、合格主張なし、F87／F86は閉じず、ガード
  不変、未決親21件不変。

- **Phase 6第46弾（KVMラボ）結果の反映、F92修正**（発見事項F92、未決事項ED-02、パッチ250〜251）：第46弾（2027-01-01、KVMラボ、パッチ248〜249到達・触れたファイルのblob一致をorigin/main afa84f4で確認。KVMラボであり従来VM第45弾本体の代替ではなく、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残ります）は脚0〜5を判定どおり格上げなしで実施しました。脚0 LAN-NAT単独（peer返信経路assert入り）PASS、F91解消を実機確認（apply→再apply→撤回→再apply全て200、identity mappingとloopback rx FIB forwarding、ping両方向5/5（mapped宛inbound含む）、iperf outbound約1.67Gbit/s・inbound約2.22Gbit/s、変換egress捕捉、LAN-src漏れ0。wanNat=falseと重ならないmapped prefixでも成立し、撤回後残留なし）。脚1 LAN-NAT＋multilink FAIL（priority/swapともapply 200、変換egressと返信をpeerで捕捉したがping 0/5・iperf双方向不達、返信がdst LAN宛のままWANへ再egressしてループ。切り分けプローブでmultilinkポリシー単独（wanNat=false、LAN-NATなし）でも再現し、F91でもF88でもありません。F88はmultilink＋wanNat形状の別観測として分離）。脚2 nat1to1回帰・重なり形状PARTIAL（nat1to1 wanNat有効でinbound/outbound ping 5/5・iperf成立、撤回挙動も正常でF90 identity抑制は壊れていません。重なり形状ではnat1 inboundは成立する一方、nat1 inbound ACLのdeny-all tailがLAN-NAT返信を落とす併用意味論の残件で、番号付けしません）。脚3 QoS policing区別・EF PASS（EFマーキングtos 0xb8をワイヤで観測、逆方向iperf 9.78Mbit/s（設定10Mbps近傍）でviolateカウンタ増加、順方向約1.60Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、policer_input -2再発なし、撤回後残留なし）。脚4 cradleガードPASS（tunnel VXLAN／IKEv2形状ともF77／F78のfail-closed名指し拒否、configVersion不変、平文・LAN-src egressなし。他5形状も全て名指し502。別観測として番号付けせず記録：cradle DIA applyがdestination空表示のIPv6 static routeで502、未割当IF残留XDPは合格条件外で継続）。脚5 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL・mapped FIB残留なし、AF-XDP復帰、管理経路無事、最終configVersion 72、秘密混入なし）。脚1の機構はF92と番号付けしました（製品欠陥、コードと失敗プローブで機構確定：multilinkのIF inventoryにWAN分類を記録する経路が無く、classify_interfaceの呼び出しが存在せず、lcp create／multilink link行の既定で全WANがLANと分類されたため、lan-rxポリシーがWAN ingressにもattachされ、分類prefixに一致する返信がWANへ再steeringされました。kernel形式の無制限to-prefix ip ruleも同型で、cradleのstatic route形式は同型ではありません）。パッチ250でplanの型付き物理IF記録から分類し、kernel steering ruleをingress IF毎に制限します。実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

- **Phase 6第45弾相当（新規KVMラボ）結果の反映、F91修正**（発見事項F91、未決事項ED-02、パッチ248〜249）：第45弾相当（2027-01-01、新規KVMラボ、パッチ247到達・blob一致確認、Ansible構築完了。従来VM第45弾本体の再開ではなく新規ラボであり、prestate configVersion 2492や残留XDP等の既存状態依存観測は従来VM側に残り、本結果で代替しません）は脚0〜4を実施しました。脚0 LAN-NAT単独（peer返信経路10.10.1.10/32 via 10.10.1.1を投入し経路表・route getでassert）FAIL（apply全て200、identity mapping実在、変換egressと返信の両方向をpeerで捕捉、LAN-src漏れ0、ping 0/5・iperf両方向不達。wanNat=falseは両方向PASS、wanNat=trueではidentity mappingがFIBに`10.10.1.10/32 local receive on p6-wan-a/1`（nat-low）を作りLAN-NAT loopback receive routeより優先され返信がLANへ戻らず、重ならないmapped prefixでも再現しました。第44弾の「返信経路欠落が有力」は本形状では否定されます）。脚1 LAN-NAT＋multilink併用FAIL（priority/swapともapply 200、LAN-src漏れ0、ping 0/5で、脚0と同じidentity local FIB機構。multilink＋wanNat単独もping 0/5でF88観測継続、判定に混ぜず、ドライバ再構成形状の差異は留保します）。脚2 QoS policingレート区別PASS（inbound policer形状で逆方向iperf 9.85Mbit/s（設定10Mbps近傍）・violateカウンタ増加、順方向1.85Gbit/sで抑えられず、有効化→再apply→撤回→再apply全て200、撤回後policer/classify残留なし、VPP MainPID不変、policer_input -2再発なし。EFマーキングは本形状では未観測（tos 0x0のみ）で、第44弾のEFワイヤ到達は否定しません）。脚3 回帰・ガードPASS一部未実施（DIA ping v4/v6 5/5・iperf 1.90Gbit/s、outbound deny単一チェーン、nat1to1 wanNat有効inbound/outbound成立。cradleガード5形状（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT）全て名指し502拒否・configVersion不変、tunnel VXLAN／IKEv2ガード形状はドライバ未構築で未実施、cradle DIA成立、未割当p6-wan-b残留XDPを合格条件外で観測、AF-XDP復帰直後のcleanup applyはF23名指し502→VPP再起動で解消）。脚4 cleanup・秘密スキャンPASS（全IF未割当、ラボ撤去、policer／NAT44／ACL残留なし、AF-XDP復帰、管理経路enp1s0＋tailscale0無事、最終configVersion 36。秘密混入なし、伏せ字化・ローテーション不要）。脚0/1の機構はF91と番号付けしました（製品欠陥、実機で機構切り分け済み、ピン留めVPP抽出物へのpg注入プローブでも再確認：identityのみではlocal配送、アドレス毎/32 rx-ip4 routeのみではout2inで`no translation` drop、両方で返信が変換されLANへegress）。パッチ248でLAN-NAT identity mapping全てにその/32 rx-ip4 routeを対で発行します。KVMラボでの実機再検証は次弾待ちで、合格主張はありません。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

- **Phase 6第44弾結果の反映**（未決事項ED-02、パッチ247）：第44弾（2026-12-30、パッチ246時点のF90 QoS policer_input再検証、製品ガード、回帰）は脚0〜3を実施しました。脚0 PASS（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状すべて名指し502拒否、拒否ごとのconfigVersion不変、撤回・DIA再apply全て200、DIA ping v4/v6各5/5、iperf 489Mbit/s成立。未割当p6-wan-bの残留XDPは合格条件外の継続観測で未解消残件です）。脚1 PARTIAL（QoSはwanNat併用・単独とも有効化→同一形状再apply→撤回→撤回後applyが全て200でconfigVersion進行、脚内apply 200が23件・502は0件で、第43弾のpolicer_input -2は実機解消。有効化中policer実在、DSCP EFマーキングがtos 0xb8でワイヤ到達（wanNat併用323件、単独274件）、wanNat併用でLAN-src漏れ0、ping／iperf成立、policer conformカウンタ増加。撤回後policer／classify残留なし、マーキング消滅（tos 0x0のみ400件）、交通復旧。policer手作業削除後の部分状態からの撤回applyも200で詰まらず交通復旧し、VPPはactive維持・再起動なしでMainPID不変を確認。PARTIALの理由はpolicingのレート区別が本形状では未証明なためです。5201／5202とも約500Mbit/sでexceed 0、egress側はtransmit-allのマーキングpolicerでレート制限の区別が出る形状ではありませんでした）。脚2 PARTIAL（DIA単独PASS、outbound deny単一チェーンPASS（5201不達・5202成立・ping成立・撤回後復旧）、nat1to1 wanNat有効PASS（inbound成立・撤回後不達・outbound成立、退行なし）。LAN-NAT単独／multilink併用ともapply 200だが交通不達（ping 0/5、inbound iperf不達）で再確認でも再現しました。ただし変換egressは実証できています（peer wan-aでsrc 10.10.1.10のecho request捕捉、reflexion-lannat translatedカウンタ増加、identity mapping 10.10.1.10実在）。返信パケット自体がpeer側から出ておらず、peer（p6-edge2）に10.10.1.10/32への経路がなくconnectedは10.10.1.0/30のみのため、返信経路欠落が有力です。第43弾脚4ではLAN-NATが成立しており本弾ドライバは第41弾ドライバ複写由来のため、製品欠陥とは断定せず新規欠陥番号は付けません。次弾でpeer返信経路を入れた形状の再検証が要ります。multilink＋wanNatはF88観測継続で、priorityはwan-a egressで変換後src 10.10.2.1（wan-bプール）、swapはwan-b egressで10.10.2.1、LAN-src漏れなし、交通成立。修正方向は決めていません。プレーン切替往復（AF-XDP→cradle→AF-XDP）は交通成立しましたが、cradle切替直後の初回DIA applyが残留XDP（p6-wan-b、xdpgeneric）で502となり次applyで200に収束しました（F90残留XDPの継続観測、手作業detach／手術なし）。脚2d撤回時にdriverのHTTP timeoutが1回発生しその間SSHも到達不能でした（VM高負荷と同時）。次apply（8.2秒）で収束し状態は回復しました。機構未確定で推測修正の材料にしません。kernel DIA・edgeAccess allowは本弾の脚に含めておらず未解消残件のままです）。脚3 PASS（cleanup・秘密スキャン：全IF未割当、ラボ撤去でnetnsなし、policer／classify／NAT44／ACL／VRF／BPF残留なし、plane.conf除去、AF-XDP復帰、管理経路enp0s17＋tailscale0無事、最終configVersion 2492。秘密スキャンでは秘密鍵・Authorization・Bearer・api keyの混入なし。password／secret文字列はbuild.log内のbindgen生成コードのみ、PSKはガード拒否メッセージ文のみで秘密値の混入なし。伏せ字化・ローテーション不要）。閉鎖主張なし、未決親21件不変。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。

- **Phase 6第43弾結果の反映、F90 QoS面修正**（発見事項F90、未決事項ED-02、パッチ245〜246）：第43弾（2026-12-29/30、パッチ244時点のF90再検証、製品ガード、QoS撤回、プレーン切替、nat1to1／edgeAccess inbound、回帰）は全脚実施しました。脚0 PARTIAL（cradleのport-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKの7形状は名指し502拒否・configVersion不変でガードPASS。初回10回詰まった撤回・DIA再applyは全て200、割当済みインタフェースの残留XDPはagentがbpf_link経由でdetachし、DIA ping v4/v6 5/5・iperf成立。ただし未割当インタフェースの残留XDPはdetachされず全プレーン切替を通して残留しラボ撤去で消えたためPARTIALで、その範囲は未解消です）。脚1 FAIL（QoSはwanNat併用・単独とも有効化・同一形状再apply・撤回・撤回後applyが全て`policer_input` retval -2で502、configVersion不変、クラッシュなし・VPP pid不変、ping／iperf成立、policerは未attachで残留、DSCPはtos 0でEFマーキングなし。F90のQoS面は未解消で、機構はその後プローブで確定しました。policer-input feature configが全く無いインタフェースへのdetachが-2を返し、パッチ239のdetach-before-attachが初回applyで必ずそれに当たります）。脚2 PARTIAL（AF-XDP→kernelは手作業なしで割当済みXDP detach・name-book変換・apply 200まで成立したがDIA ping v4/v6 0/5・iperf不達で、機構は本弾証拠では未確定・未解消。kernel→AF-XDPとAF-XDP→cradle→AF-XDPは手作業なしで収束しping 5/5・iperf成立、管理経路は全切替で無事）。脚3 PARTIAL（nat1to1 wanNat有効は解消確認：apply・再apply・撤回・再apply全て200、inbound／outbound成立、static mapping横のidentity mappingは抑制。inbound複数はport-forward成立・deny側不達は期待どおりだが、edgeAccess allow不達で併用中outbound pingも0/5、撤回後復旧。identity mappingとACL permitは描画されており、edgeAccess allowは未解消。他WAN意味論は判定に混ぜていません。wanNat=falseのpf／nat1to1は退行なし）。脚4 PASS（DIA単独、multilink rules→空遷移、outbound deny単一チェーン、LAN-NAT単独／multilink併用steeringは全てapply・再apply 200・交通成立・LAN-src漏れなし。multilink＋wanNat priorityではwan-a egressの変換後srcが10.10.2.1で、F88のpoolがegressに束縛されない観測が継続。判定には混ぜていません）。脚5 PASS（cleanup：全IF未割当、ラボ撤去、NAT44／ACL／policer／classify／BPF／VRF残留なし、plane.conf除去、管理経路無事、AF-XDP、最終configVersion 2404。証拠の秘密スキャンはcleanでローテーション不要）。パッチ245はプローブで証明できたQoS機構（Delete意図の`policer_input` -2と同型の`qos_mark` disable -54を成功として分類）を修正します。実機再検証は第44弾待ちで合格主張はありません。kernel DIA不達、edgeAccess allow、未割当インタフェース残留XDPの範囲は未解消のままです。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定です。閉鎖主張なし、未決親21件不変。

- **Phase 6第42弾結果の反映、F90修正**
  （未決事項 ED-02、パッチ239〜242）：第42弾（2026-12-29、F89収束再apply、F90 QoS撤回・プレーン切替、F87／F86再検証、回帰）は全脚実施した：脚0製品ガードPASS（cradle 7形状を名指し502拒否、configVersion不変）だがcradle DIAはFAIL（AF-XDP→cradle切替後もVPP XDP driverプログラムが残留し交通をブラックホール、手作業detach＋zebra-rs再起動で回復、回復要因の分離は未実施）；脚1中核PASSでF89解消確認（ラボname-book手術後、wanNat DIA初回＋同一形状2・3回目apply全て200、変換送信元、iperf、未招請inbound drop；multilink＋wanNat priority／swap成立、F88観測継続でpriorityはegress wan-a・変換送信元10.10.2.1；port-forward（wanNat有効）PASS；nat1to1（wanNat有効）はinbound Connection refusedでFAIL、outbound成立・wanNat=falseではinbound成立；inbound複数はpf 15201成立・5202拒否だがedgeAccess allow 5201はtimeoutで不成立；プレーン切替復帰FAIL、AF-XDP→kernelはapply 200でもXDP残留でping 0/5、kernel→AF-XDPはname-book脱落で全apply 502、手作業なしでは回復しないことを3回再現）；脚2 FAIL、F90が3回再現（QoS投入・再apply 200、DSCP EFマーキング捕捉、撤回でwanNat併用・単独ともVPPがpolicer_plugin.soでSIGSEGV；VPP再起動面のname-book保持とwatchdog・agent再起動後apply 200は確認、ただしVPP MAC変更後のstale ARPで交通回復まで含めるとPARTIAL）；脚3 F87／F86再検証PASS、閉鎖主張なし（multilink＋wanNat priority／swap／carrier、pf／nat1to1 wanNat=false）；脚4回帰PASS／PARTIAL（DIA、outbound deny単一チェーン、LAN-NAT単独／併用、multilink rules→空遷移PASS；tunnel VXLANはカプセル化egress・平文なしでPARTIAL、end-to-end未証明；kernel pf／nat1はXDP残留の影響あり）；脚5 cleanup PASS（configVersion 2299、全IF未割当、AF-XDP、管理経路enp0s17＋tailscale0無事、残留なし、秘密スキャン clean）。パッチ239〜241はプローブで証明できた部分（再apply後のpolicer-input重複attachが撤回でクラッシュする件、name-bookプレーン切替変換、XDP残留detach＋読み戻し、nat1to1 identity抑制、原典parityとしてのedgeAccess identity描画）を修正する。実機再検証は第43弾待ちで合格主張なし。ガード解除・edgeAccess他WAN意味論・F88修正方向は本人判断のまま未決定。閉鎖主張なし、未決親21件不変。

- **Phase 6第41弾結果の反映、F89・F90修正**
  （未決事項 ED-02、パッチ236〜238）：第41弾（2026-12-29、F87再検証、F88観測、回帰）は、途中のVM到達不能と再起動を挟み再開後に全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変。cradle DIA v4/v6は手作業XDP detach後に5/5回復し、ラボ遷移artifactとして記録、applyが200を返し続けた観測は番号なしで保持）；脚1 F87再検証は新規F89でFAIL（wanNat DIA初回apply 200で変換・応答配送・iperf 392 Mbit/s・未招請inbound drop成立、ただし同一形状2回目applyが502。multilink＋wanNat priorityはegress wan-aで変換後送信元10.10.2.1（wan-bのpool）、iperf 482 Mbit/s、swap applyは502でsteering不動。port-forwardは502部分適用下で交通成立も撤回が効かず、nat1to1 inboundはwanNat形状で未証明。部分適用回復とプレーン切替復帰はPARTIAL。pf／nat1to1のwanNatEnabled=falseはPASS、inbound複数はedgeAccess allow 5201不成立・pf 15201成立・5202拒否で、edgeAccess allow不成立は番号なしのF85 inbound残件として機構未確定のまま保持）；脚2 F88観測完了（priorityはegress wan-a・送信元10.10.2.1、swapはegress wan-b・送信元10.10.2.1、carrier failoverはegress wan-b・送信元10.10.2.1、全状態LAN送信元0、ping 5/5、iperf 412〜473 Mbit/s。観測のみで修正方向は未決定）；脚3回帰はDIA PASS、outbound deny PARTIAL（執行成立、applyは502部分適用）、QoS FAIL（F89部分適用でDSCPマーキングなし、policing区別不安定、新規F90は後述）、LAN-NAT単独／併用とmultilink rules→空遷移はFAIL（F89部分適用）、tunnel VXLAN PARTIAL（カプセル化egress証明、平文LAN送信元なし、対向終端が無くend-to-end未証明）、kernel pf／nat1to1 PARTIAL（プレーン切替後のXDP dispatcher残留、ラボartifactか製品残留か未確定で番号なし）；脚4 cleanup PASS（configVersion 2092、全IF未割当、AF-XDP、管理経路無事、残留なし。証拠の秘密スキャン問題なし）。F89（製品欠陥、機構証明済み、パッチ234起因）：nat44_ed_output_interface_get読み戻しが定義にあるu32 cursorを欠いた空bodyを送り、ピン留めVPPは切り捨てメッセージを記録して何も返さなかったため、output登録済みと判定できずWAN NAT形状の収束再applyが全て502で詰まり部分適用が残った。パッチ236でコード修正済み（cursor送信と継続、同型面dump／get監査は他に欠落なし）、実機再検証待ち（第42弾）、合格主張なし。F90（製品欠陥、再現2回）：QoS撤回後のpingでVPPがpolicer_plugin.soでSIGSEGVし、watchdog復旧は再起動直後VPPの空dumpに対してname-bookのpci:記録を脱落させ（F29残留除去の誤発火）、復旧applyが全て詰まった。クラッシュ機構は未証明（qos-onはF89で502部分適用、policer中途残留が引き金とみられる）で、コード側で確定できる記録・順序・name-book部分はパッチ237で修正済み、実機再検証待ち（第42弾）、合格主張なし。F87／F86は閉じていない。F88は観測記録のままで修正方向未決定。ガード解除、edgeAccess他WAN意味論、edgeAccess allow／XDP残留の残件は本人判断でここでは決めない。閉鎖主張なし、未決親21件不変。

- **Phase 6第40弾結果の反映、F87修正・F88候補**
  （未決事項 ED-02、パッチ234〜235）：第40弾（2026-12-28、F84遷移、F85 deny執行、F86 multilink＋wanNat、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA v4/v6維持。製品ビルド復帰後も拒否を再確認）；脚1 F84遷移PASS（未割当→bridge・割当→bridgeともapply 200、bpftoolでbridge memberはreflexion_puntのみでcradle_tc/cradle_egress/XDP付着なし、member L2・SVI・transitともv4/v6双方向5/5、撤回残留なし。ただし未割当状態のWAN-Bはlink UPで、第39弾のlink DOWN条件そのものは再現していない留保付き。付着状態と交通の直接証明は両方向で成立）；脚2 F85 deny執行PARTIAL（outboundはPASS：単一チェーンACLでdeny 5201はタイムアウト拒否、permit 5202は348 Mbit/s、default 5203は344 Mbit/s、撤回残留なしで5201は520 Mbit/sに回復。inbound単独もPASS：edgeAccess allow 5201は633 Mbit/s、5202はdeny-all終端で拒否。inbound複数（edgeAccess allow＋portForward）はF87でapply 502となり未証明。部分結果を格上げしない）；脚3 F86 multilink＋wanNatはFAIL・未証明（priority／swapともF87でapply 502、ping 0/5。steering自体とcarrier切替はwanNat off形状で成立し、fwabfのarc順序はACL・QoS・LAN-NAT・local-control・nat-pre-out2inの全てより後ろであることを直接証明。egress送信元変換と応答配送は未証明でF86は閉じていない）；脚4回帰PARTIAL（AF-XDP port-forward／nat1to1はF87でapply 502・交通未証明、撤回200。kernel port-forward／nat1to1はプレーン切替のラボ残留で交通未証明、本弾の合格に含めない。DIA単独5/5、QoS DSCP EFをワイヤで確認、LAN-NAT単独inbound 578 Mbit/s、LAN-NAT＋steering併用は0/5で機構未確定、tunnel VXLAN交通未証明・平文egress観測なし、multilink rules→空遷移未証明、cradle検証ビルドのdeny／port-forward／nat1to1／LAN-NATは未変換egressなしで成立、プレーン切替はF87で部分成立）。F87（製品欠陥、機構証明済み、パッチ232起因）：VPP系でWAN NAT形状（wanNatEnabled DIA、multilink＋wanNat、portForward／nat1to1）のapplyが全て502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`となり、feature-out登録が部分適用残留として残った。ピン留めVPP（27.02-rc0~975-g84d995637）プローブで確定：feature-out単独ではpostroutingが有効化されずin2out未変換（port-forward out2inは成立）；output登録単独で両arcが有効化され、in2out変換・セッション応答・port-forward out2in・未招請dropが全て成立（ABF steering模擬でもegress決定後変換が成立、fwabf自体は未実測）；両登録は排他的で後から追加した方が-81を返すため、-81は安全なoutput登録済みと危険なfeatureのみ状態の両方で出て、盲目的な冪等分類は不可；featureのみ状態からの回復はfeature削除→output追加の順でのみ可能；交差削除は他方を消さない。パッチ234でコード修正済み（output登録のみ描画、-81は`nat44_ed_output_interface_get`読み戻しで判定し、featureのみ残留は1回だけ回復を試み失敗時は名指しエラー。port-forward経路はwanNatEnabled=falseのWANにもoutput登録を描画する——一般WAN NATの切替によらずout2in arcが要るためで、留保として記録——一方kernel-owned WANにはVPP NAT行を描画せず一般NAT描画と揃えた）、実機再検証待ち（第41弾）、合格主張なし。F88候補（機構はプローブ証明済み、F87とは別問題、推測修正なし）：二重WANプールでは変換送信元がegressに束縛されず先登録poolが選ばれ、パッチ232のegress pool選択主張は反証された。第41弾で送信元をegress別に確認する（failover含む）までF86は閉じない。ガードは解除しておらず、edgeAccess他WAN意味論は本人判断でここでは決めない。VM cleanup完了、configVersion 1905、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。

- **NAT44 output登録のみへ寄せ、feature-out行を除去**
  （欠陥F87、未決事項ED-02、パッチ234）：VPP系WAN NAT
  （wanNat DIA、multilink＋wanNat、port-forward／nat1to1）は
  `nat44 output-interface`登録のみを描画する。ピン留めVPP
  プローブで、output登録単独でpostrouting in2outとout2inの
  両arcが有効化されることを確認した。パッチ232が並べて描画した
  feature-out登録はpostroutingを有効化せず、両登録は排他的なため、
  WAN NAT applyは全て-81 `VALUE_EXIST`で失敗しfeatureのみの状態が
  残った（第40弾）。output追加が-81を返した場合は
  `nat44_ed_output_interface_get`読み戻しで判定する——登録済みなら
  収束再apply、無ければfeature削除→output再追加を1回だけ試みて
  featureのみの残留から回復し、失敗したら名指しエラーで止める。
  盲目的な冪等分類はしない。削除はどちらの登録も消去する。
  実機再検証待ち（第41弾）、合格主張なし、ガード不変、未決親21件不変。

- **Phase 6第39弾結果の反映、F84〜F86の修正**
  （未決事項 ED-02、パッチ230〜233）：第39弾（2026-12-28、漏れ窓再定量、AF-XDP ACL撤回、回帰）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；脚1漏れ窓再定量PASS（deny対象UDP 500pps＋masquerade 500pps、再構築12 applyで未変換漏れ0件、masq捕捉39,924件全件変換済み、LAN送信元0、nftサンプラ4,512件でテーブル不在0——パッチ227が実機で漏れ窓を閉じた）；脚2 AF-XDP ACL撤回は撤回PASS（port-forward／nat1to1／edgeAccessとも撤回apply全て200、ACL残留なし、撤回後交通拒否——F83実機解消。edgeAccess他WAN到達607 Mbit/sは同型の意味論観測として記録し判定に混ぜていない）、outbound policy全撤回も200・残留なしだがdeny執行自体が不成立のため脚全体はPARTIAL（新規F85）；脚3回帰PARTIAL（cradle検証ビルドのdeny／LAN-NAT／port-forward／nat1to1とkernel port-forward／nat1to1はPASSで未変換egressなし。bridgeは未割当状態から入る遷移でmember L2 v4・transit v4がブラックホール（新規F84）、multilink steering＋wanNatEnabled併用ではLAN送信元のまま未変換egressし応答が配送されず不成立（新規F86、wanNat offでは成立））；脚4 multilink rules→空遷移プローブはクリーン（apply 200、ml ACL残留なし、ping回復）。F84：cradle bridgeへWAN-B未割当（link DOWN）状態から入るとbridge memberにcradle_tc/cradle_egress/XDPが付着しmember L2 v4・transit v4がブラックホールになった（ARP解決、v6/SVI成立、apply 200）。割当状態から入ると成立し、zebra-rs再起動＋applyで回復——収束が遷移履歴依存。パッチ231で修正済み（bridge memberはebpf無効を明示描画）、実機再検証待ち。F85：VPP系outbound deny ACLが生成されるがLANへ適用されずdeny対象iperfが489 Mbit/sで成立した（fw-default-allowの後続適用がインタフェースのinput ACLリストを置換）。パッチ230で修正済み（インタフェース毎単一チェーンACL、inboundも同型）、実機再検証待ち。F86：AF-XDP multilink steering＋wanNatEnabled併用でsteered egressがLAN送信元のまま未変換で出て応答が配送されず不成立だった（apply 200、開示noteなし。steeredパケットがDPO impositionでNAT44 in2outより前にfeature arcを離れるため）。パッチ232で修正済み（NAT44 output-feature変換＋fwabf arc順序固定）、実機再検証待ち。ガード解除の材料は揃った（漏れ窓0件、F83実機解消、cradle検証ビルドでdeny/LAN-NAT/port-forward/nat1to1の定常執行と撤回が成立し未変換egressなし）が、ガードは解除していない：ガード解除とedgeAccess他WAN意味論は本人判断でここでは決めず、F84をその束に含めるかも同じ判断に含む。tunnel/IKEv2ガードは維持する。VM cleanup完了、configVersion 1775、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変。

- **Phase 6第38弾結果の反映、nft原子置換とACL detach先行の修正**
  （未決事項 ED-02、パッチ227〜229）：第38弾（2026-12-28、F82実機再検証、遷移漏れ窓の機構確定、F83）は全脚実施した：脚0製品ガードPASS（port-forward／nat1to1／edgeAccess／outbound deny／LAN-NAT policy／tunnel VXLAN／IKEv2 PSKを名指し502拒否、configVersion不変、DIA維持。製品ビルド復帰後も拒否を再確認）；cradle（検証ビルド、deny/LAN-NATガードのみ解除）はport-forward PASS、nat1to1 PASSで未変換LAN送信元はワイヤに出ず、edgeAccessはPARTIAL；kernelはport-forward PASS、nat1to1 PASS、edgeAccess PARTIAL；AF-XDPは3形状とも交通成立だがPARTIAL。F82は3プレーンとも実機解消した。edgeAccessは指定外WANで全プレーン素通し（ACLは指定interfaceにのみ付き、他WANにinboundポリシーが無い）で、番号付けせず意味論観測として記録する。inbound deny-allを全WANへ広げるかは本人判断で、ここでは決めない。脚2遷移漏れ窓は機構がnft側と確定し、合格主張なし（1,276件、12クラスタ、各約0.185〜0.242秒、全件未変換。クラスタ中もpunt run_cntは全量継続し、nftサンプラがテーブル不在・不完全を捕捉——rebuild_nftのflush→delete→逐次再投入の窓。定常時deny実効）。パッチ227で修正済み（単一の原子的なnft -f -トランザクション）、実機再定量待ち。新規F83：AF-XDP inbound ACL撤回が毎回502 acl_del retval -142 ACL_IN_USE_INBOUND（plan順撤回が適用中のまま削除し、オブジェクトが未適用で残留）。パッチ228で修正済み（detach先行）、実機再検証待ち。VM cleanup完了、configVersion 1613、全IF未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していない（deny/LAN-NAT/tunnel/IKEv2維持）。ガード解除とedgeAccess他WAN意味論は、第39弾再検証後の次段判断である。

- **Phase 6第37弾結果の反映**（未決事項 ED-02）：
  文書のみ、判定どおり、格上げなし。第37弾（2026-12-27、F76 punt再検証。ガード一時解除は検証ビルドのみで、製品ビルドのガードは維持）は全脚実施しました：脚0ガードPASS（deny outbound／inbound、port-forward、LAN-NAT、tunnel none、IKEv2 PSKはいずれもHTTP 502で形状名指し拒否、configVersion不変、DIA維持）。脚1 masquerade PASS。脚2 punt直接証明PASS（tcx順序reflexion_punt→cradle_tc、routed_macs、run_cnt増加）。脚3 QoS PASS（HTB上限実効、DSCP EFがワイヤ到達。逆向きpolicer区別が出現しましたが記録のみで、F79の格上げはしません）。脚4 steeringはラボ形状補充後にPASS（priority／swap）、load-balancingは単一egressのみで開示残件です。脚5 bridge PASS。脚6遷移・再起動PASS。脚7遷移漏れ窓は漏れありで合格主張なし（合計1,044件、10クラスタ、各約0.19〜0.24秒、全件未変換、定常時denyは実効、機構未確定）。脚8a deny PASS、8b LAN-NAT 1:1 PASS、8c inbound deny-all PASS、8d port-forward FAIL（新規F82）、8e deny＋LAN-NAT併用PASS。F82は、backend syncgenが`classification.destination.ipProtoPort`の中身を`destination`直下へ平坦化する一方、agentは`destination.ipProtoPort.interface`を読むため、保存形状のport-forward（および同型のnat1to1）が全プレーンで常にapply失敗する欠陥です。パッチ225で修正済み、実機再検証待ちで、合格主張はしません。VM cleanup完了、configVersion 1482、全インタフェース未割当、AF-XDP製品ビルド、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除しません（deny／LAN-NAT／tunnel／IKEv2維持）。遷移漏れ窓の機構切り分けとガード解除判断は次段です。

- **Phase 6第36弾結果の反映**（未決事項 ED-02）：
  文書のみ、判定どおり、格上げなし。第36弾（2026-12-27、F76〜F78橋渡しpuntプローブ。プローブ弾であり、手作業成立は方式証明までで製品合格ではありません）は全脚実施しました：脚0ガード・F81成立（masquerade単独は開示noteが実態一致でapply成功、firewall deny／LAN-NAT／tunnel／IKEv2はいずれもHTTP 502で形状名指し拒否、configVersion不変、部分適用なし、DIA維持）。F76は部分成立で橋渡し中核が成立しました（routed port宛IPv4をcradle_tcより前の手作業tcx puntでkernelへ渡すとmasqueradeとLAN-NATが双方向成立し、fragment／ICMP error、priority／swap steering、bridge回帰も成立、関係捕捉に平文・未変換egressなし）が、firewall denyは製品描画形では不成立でした：fwd VRF配下ではnftables forward hookのINが物理ingress名でなくfwdになるため、iifname描画の是正が必須です（F76副機構、新規番号なし）。load-balancingは分散しませんでした（kernel tableの単一nexthop、egressはWAN-B単独。未成立として開示）。punt併用でDSCPマーキングはワイヤに出ましたが（EF）逆向きpolicer区別は依然なく（F79残件）、HTB上限は実効のままでした。遷移漏れ窓の定量は未実施です（開示）。F77は不成立でした：tunnel decapはXDP段（cradle_xdp）で消費されTC puntに届かず、enslavement／静的neigh／port化／GREの各形とも交通不成立でした。F78は部分成立でした：charonをfwd VRFで起動するとSAが確立し再起動後も再確立しましたが、内側交通は不成立（F77依存）でpeer-origin initiateも未成立でした。fail-closedは保持され平文egressはありませんでした。新規欠陥なし。VM cleanup完了、configVersion 1388、全インタフェース未割当、AF-XDP復帰、残留なし。閉鎖主張なし、未決親21件不変、ガードは解除していません。同時進行の本実装（別担当）ではF76 punt拡張A（routed port宛IPv4をreflexion_puntでkernelへpuntし、nftables forward／input／classifyのiifnameをfwd VRF下でも効く形へ是正）を製品コードへ入れますが、ガード解除は本実装＋再検証合格後で、本パッチ群では解除しません。tunnel／IKEv2ガードは維持します。F77／F78はDプローブ（routed portのeBPF無効化）か制限正式化かの次段判断として残し、ここでは決めません。

- **Phase 6第35弾結果の反映**（未決事項 ED-02）：
  文書のみ、判定どおり、格上げなし。第35弾（2026-12-27、cradle完成脚）は全脚実施しました：A2 IPv6 PASS、B1 multilink中核 PASS、B2 quality PASS、B3 carrier PASS、B5 ECMP PASS。A1 NAT／firewall FAIL（F76）、A4 LAN-NAT FAIL（F76）、A3 tunnel FAIL（F77）、A7 IKEv2 FAIL（F78）、A5 QoS FAIL（F79：HTB上限は実効、DSCPマーキングと逆向きpolicer区別なし）、A6 PARTIAL、B4 IPv6 multilink PARTIAL（priority脚はラボpeerアドレス喪失で未証明）、B6 tunnel egress blocked（前提A3 FAIL）、B7 PARTIAL／BGPはFAIL（F80：zebra-rs文書拒否）、B8 blocked。開示noteは全applyで不在でした（F81）。VM cleanup完了、configVersion 1270。閉鎖主張なし（ED-02a.4／b.4、ED-08、ED-02f.4、ED-04d、AG-09bはいずれも全脚合格ではありません）、未決親21件不変。本人決定（2026-12-27、推奨どおり全部・例外なし）：F76〜F78のfail-open形状は名指し拒否でfail-closed化します（firewall deny／LAN-NAT（1:1・port-forward含む）／tunnel／IKEv2（PSK・証明書含む）は即時、masquerade単独は橋渡しpuntプローブまで開示＋記録で様子見、本命は橋渡しpuntでプローブ不成立なら制限を正式化、cradleは必須バリアント維持、上流報告は文案まで（別担当）、F79は開示受容枠）。実機再検証はpush後の第36弾です。

- **Phase 6第34弾結果の反映、F74閉鎖、閉鎖監査
  記録**（未決事項 ED-02）：文書のみ、datapath
  変更なし、格上げなし。脚1メンバー間L2 PASS、
  脚2機構直接証明PASS（BUM注入前後でcradle ebpf
  stats／run_cnt不変、flood主体はpunt後kernel
  bridgeと証明）、脚3 MLD／RA PARTIAL／未証明、
  脚4直接deb未実施、脚5 F75制限のみ、新規欠陥
  なし、configVersion 1171。F74は第32弾SVI・
  第33弾transit中核・第34弾メンバー間L2＋機構
  証明で閉鎖し、MLD／RAとF75は分離した残件です。
  監査ではED-02b.1（修正後kernel品質合格なし）、
  ED-02b.2／ML-01a（gateway6後IPv6 multilink合格
  なし、tunnel-loopback／enforcement脚なし）、
  ED-02g／ED-05とED-02h.4（正式apt／冪等
  キャプチャなし）は閉じません。第35弾cradle
  完成脚（ED-02a.4残り、ED-02b.4／ED-08、
  ED-02f.4／AG-09b同乗、MLD／RA・直接debは判断
  待ちで同乗未定）をrunbookに固定し、runbookの
  ED-02b.4 N/A記述を登録簿（ED-08実装済みの
  ため必須）に合わせて直しました。閉じる親は
  なく未決親21件不変。

- **F74 floodをswitch意味論として受容、
  第34弾合格条件を置換**（未決事項 ED-02、
  本人決定2026-12-26）：文書のみ、
  datapath変更なし。他bridgeメンバーへの
  BUM floodはVPP bridge domain・cradle
  L2_MEMBERS・kernel bridge三面共通の
  switch意味論として受容し、メンバー隔離は
  実装しません。第33弾の「LAN ARP／NS
  漏れなし」条件は第34弾メンバー間L2脚
  （ARP／NS解決とunicast双方向、
  broadcast／multicast到達、FDB学習、
  既知unicastの不要floodなし、SVI／transit
  退行なし、撤回残留なし）へ置換し、
  機構直接証明キャプチャ、MLD／RA再試行、
  直接deb（実走しない限り未実施）、F75制限を
  併記しました。第33弾transit中核は維持し、
  F74は閉じず、ED-02b.1／b.2・ML-01a・
  ED-02a.4／b.4閉鎖主張なし、未決親21件不変。

- **Phase 6 第33弾結果の反映、F74 flood機構記録、
  本人決定待ち**（未決事項 ED-02）：判定どおり
  記録し格上げなし、datapath変更なし。脚1 F74
  PARTIAL（transit中核は実機成立、双方向5/5・
  撤回再apply後も成立、iperf約338／296 Mbit/s、
  TTL／hlim減衰、パッチ214はtransit中核について
  証明済み。LAN ARP 1件・NS 1件が他bridge
  メンバーへfloodし漏れなし条件未達）、脚2 MLD・
  脚3 RAはPARTIAL／未証明（kernel report捕捉
  なし、RA daemon不在）、脚4直接deb未実施、
  脚5 F75制限のみ、configVersion 1129。floodは
  punt後kernel bridge floodingで、VPP BD・
  cradle L2_MEMBERS・kernel bridge三面共通の
  switch意味論。メンバー隔離は意味論変更で
  本人決定待ちです。ED-02b.1／b.2・ML-01a
  閉鎖主張なし、閉じた親はなく未決親21件不変。
- **cradle punt配線、clsact flower描画撤去**
  （finding F68／F74、未決事項 ED-02）：cradle
  プランは`tc flower` host command（tcxがclsact
  より前で走るため一度も実行されなかった、第29弾
  実測）の代わりにtyped `cradle_punt` section
  （port＋bridge SVI、subnet broadcast含む
  plan静的ローカルアドレス）を持ちます。real
  targetは変更前にkernel >= 6.6＋object loadを
  preflightし、host command後・zebra-rs文書直前に
  runtime収集ローカルアドレスを畳んで
  `reflexion_punt`を`LinkOrder::first()`でattach、
  文書後に陳腐化link detachとtcx順序検証／修復を
  行います（外国puntは名指し拒否）。runtime
  再収束と起動時1回の再収束でagent／zebra-rs
  再起動後も再attachします。Ansibleはcradleに
  kernel >= 6.6をassertし、agent unitに
  CAP_BPF／CAP_NET_ADMIN（root実行）要件を記録
  しました。tc teardown機構はflower時代プラン
  からの移行契約として残します。unit／fake seam
  検証のみで、実機の順序／交通証明は次弾です。
  閉じる項目はなく未決親21件不変です。

- **Phase 6 第32弾結果の反映、F75記録、F74
  transit修正コード実装**（未決事項 ED-02）：
  判定どおり記録し格上げなし。全脚実行：脚1 F74
  PARTIAL（SVI echo IPv4／IPv6とも2周5/5でSVI部
  解消も、bridge transit双方向・iperf全て0/5、
  LANフレームがWAN経由L3転送でなく別bridge
  メンバーへL2 flooding）、脚2 A冷状態ND PASS
  （gateway／client2／逆向きping6・IPv4双方向・
  WAN gateway全て5/5、WAN-B放出なし、iperf約
  373／395 Mbit/s sender SUM・単一VM veth、F68
  冷状態ND解消確認。F68脚のみでcradleプレーン
  全体・multilink合格ではない）、脚3同型面
  PARTIAL（ARP・ff02::1／::2応答、broadcast／
  DHCP／multicastのWAN放出なし、plain DIA全5/5、
  kernel QoS HTB・撤回後再apply・全5/5、RSはLAN
  捕捉まででRA応答未証明）、脚4 MLD未証明
  （join／query窓でreport捕捉できず、脚5で遅延
  MLDv2 report 1件観測も製品欠陥と判定しない）、
  脚5 VLAN FAIL制限F75（tagged ARP／NSはpunt
  成立・応答も、taggedローカル宛unicast echoは
  puntされずWAN-Aへ転送され0/5）、脚6再起動順序
  PASS（両順序とも手動applyなし復旧、iperf約
  456／426 Mbit/s）、脚7撤回残留PASS（VRF・br1・
  punt／cradle tc・bpffs残留なし）。直接deb
  未実施、VM cleanup完了configVersion 1106。
  その後パッチ214でF74 transit修正をコード
  実装済みです：local_macs mapでSVI MAC宛のみ
  punt（SVI MACのみruntime収集、routed MAC除外）、
  VRRP仮想MAC transit未対応、実機未証明で第33弾
  待ちでありtransit合格は主張しません。F75は
  制限明記のみ（手動subifアドレスがplanの
  local_addrs mapに無く、保存VLAN deviceType
  deferred）で修正未着手、VLAN本実装時判断です。
  ED-02b.1／b.2・ML-01a・ED-02a.4／b.4閉鎖主張
  なし、閉じた親はなく未決親21件不変。
- **Phase 6 第31弾結果の反映、F74記録、Aコード
  実装**（未決事項 ED-02）：判定どおり記録し
  格上げなし。全脚実行：脚1 F71 PASS（cand-off
  3回とも200、空形状でfwd VRF残留なし、routing
  単独OSPFで宣言＋ネスト参照描画・apply200）、
  脚2 F72 PASS（zebra-rs再起動が手動applyなしで
  復旧、再起動後running-config空{}を実測確定、
  agent再起動tick経路も復旧、空形状でループ
  なし）、脚3 F73 PARTIAL（br1 addr6描画・冷状態
  ND NA成立も、SVI echo・bridge交通は全て0/5で
  新規F74）、脚4 A前提PARTIAL（predicate対照
  再確認——punt4はgateway宛ping6 5/5もclient2宛・
  逆向き0/5、punt5は全て5/5。bpffs prog pin
  成功で第30弾の一律EPERM再現せず原因未確定・
  fd保持前提不変、MLD未証明、VLANローカル宛
  unicast未実測）。直接deb未実施、VM cleanup
  完了configVersion 1070。F74はF73描画修正とは
  別で、member ingress L2段でSVI宛unicast／ARPが
  local delivery前に消費されることを証拠で確定
  しました。パッチ210でSVIアドレスをzebra-rs
  文書へ描画し、211〜212でA tcx punt（eBPF punt、
  aya loader、flower描画撤去）をlocal-address
  punt付きで実装・配線しましたが、datapath実効は
  実機未証明で第32弾待ちであり、上記210〜212の
  bulletは実機証明を主張しません。ED-02b.1／b.2・
  ML-01a・ED-02a.4／b.4閉鎖主張なし、閉じた親は
  なく未決親21件不変。
- **Phase 6 第30弾結果の反映、F71〜F73コード
  修正**（未決事項 ED-02）：判定どおり記録し
  格上げなし。全脚実行（配備scp承認タイムアウト
  で一度停止後再開）：脚1 F70 PARTIAL（Invalid
  handle解消・復旧apply2周全て200も撤回
  cand-offが新規F71で4回502）、kernel QoS
  同型面PASS（全apply200）、脚2 A tcx prepend
  PARTIAL中核成立（順序・冷状態ND・WAN放出
  なし・unicast退行なし実測。pin adopt・SVI
  不成立で厳密条件未達、B切替不要）、脚3冷状態
  ND・同型面PARTIAL（全形状5/5、撤回502 F71、
  MLD未証明）。直接deb未実施、VM cleanup完了
  configVersion 1031・br1残留解消。観測可能な
  修正：パッチ206で転送VRFの宣言とネスト参照を
  一体化（空形状はどちらも描画せず、routing
  単独形状は両方描画）し撤回が自己矛盾で失敗
  しなくなり、パッチ207でzebra-rs再起動時に
  保存プランを自動復旧（watchdog、engine経由
  full sync、単一適用者維持。再起動後
  running-config空は未実測で第31弾捕捉で確定）、
  パッチ208でbridge addr6をadd-switch経由で
  cradle／VPP SVIへ運びます（kernel bridge
  未描画はparity残件として名指し）。A本実装
  前提としてpredicate拡張、bpffs pin EPERM
  原因、VLANローカル宛unicast・eBPF license
  判断が残ります。ED-02b.1／b.2・ML-01a未閉鎖、
  閉じた親はなく未決親21件不変。
- **Phase 6 第29弾結果の反映**（未決事項 ED-02）：
  判定どおり記録し格上げなし。脚1順序確定PASS
  （bpftoolでtcx/ingress cradle_tc link attachが
  clsact flowerより前であることを実測）、脚2
  PARTIAL（F69再apply・撤回PASS、復旧は新規F70で
  502）、脚3冷状態ND FAIL（F68継続）、脚4 FAIL・
  未証明。直接deb未実施、br1残留。F70（撤回後
  空フックのInvalid handle不在形）はパッチ203で
  qdisc読み戻しゲートによりコード修正済み、
  パッチ204で空cradle形状はfwd VRFを描画せず、
  A tcx prependプローブは第30弾待ち（不成立なら
  Bへ切替）。ED-02b.1/b.2・ML-01a未閉鎖、未決親
  21件不変。
- **Phase 6 第28弾結果の反映**（未決事項 ED-02）：
  判定どおり、格上げなしで記録しました。脚1
  冷状態 ND 中核は FAIL（F68 継続。IPv4 PASS、
  管理デフォルト不変）。脚2 フィルタ順序・
  WAN 放出は FAIL（flower は描画済みだが
  pref1 カウンタは冷状態 NS 12発で不増、
  WAN 放出・NA なし）。脚3（非 VRF 対照・
  同型面）と脚4（bridge SVI・再起動／
  プレーン切替後の冷状態再開・撤回残留）は
  停止条件で未実施、直接 deb フォールバックも
  未実施です。新規 F69（2回目以降の apply が
  全て tc teardown の ingress／clsact 名前
  不一致で502、撤回含み cleanup 留保）は
  パッチ201でコード修正済み、実機再検証は
  第29弾待ちです。F68 の順序切り分けでは、
  cradle TC は tcx link attach（aya 0.14 が
  kernel >= 6.6 で tcx を自動選択）で clsact
  filter より前に走るため flower pref1 は NS に
  届きません——一致条件ではなく順序の問題で、
  確定度は高いが bpftool による確定は未取得
  です。自前 tcx prepend が本命の回避策ですが
  実装しておらず、上流 datapath の punt が
  本筋です。ED-02b.1／b.2・ML-01a は閉じず、
  閉じた親はなく未決親21件不変です。
- **Phase 6 第27弾結果の反映**（未決事項 ED-02）：
  判定どおり、格上げなしで記録しました。PASS：
  F65 AF-XDP carrier 除外（欠落1発、約0.41秒、
  failback）、F67 DHCP 学習候補（実リース、被覆
  なし形状の名指し保留、dhcp＋gateway6）、
  プレーン切替残留。PARTIAL：F66 cradle `fwd`
  VRF（IPv4 全形状 PASS、iperf 約489 Mbit/s、
  管理デフォルト不変。IPv6 は全形状0/5、新規
  F68）。直接 deb フォールバックは未実施です。
  F68 punt フィルタはパッチ199でコード実装済み、
  実機再検証は第28弾待ちです。ED-02b.1／b.2・
  ML-01a は閉じず、閉じた親はなく未決親21件
  不変です。
- **Phase 6 第26弾結果の反映**（未決事項 ED-02）：
  判定どおり、格上げなしで記録しました。PASS：
  F62、F61 kernel carrier／monitor、F61 AF-XDP
  monitor、cradle 描画・読み戻し（F63）、RA 学習、
  Tunnel デフォルト。FAIL：AF-XDP carrier（F65）、
  cradle 交通（F66）、DHCP 学習（F67）。プレーン
  切替は PARTIAL。F65〜F67 はパッチ195〜197で
  コード修正済み、実機再検証は第27弾待ちです。
  ED-02b.1／b.2・ML-01a は閉じず、閉じた親はなく
  未決親21件不変です。
- **Phase 6 第25弾結果の反映**（未決事項 ED-02）：
  登録簿・互換マトリクス・Phase 6 ランブック
  （日英）に第25弾（2026-12-25、単一VM netns版）を
  判定どおり、格上げなしで記録しました。AF-XDP
  静的候補中核は PASS（metric 順序／swap、同 metric
  ECMP、link-local gateway6、ホスト main 既定経路
  不変、F60 の502解消）、carrier／monitor／再起動／
  撤回は PARTIAL（F61）、kernel は PARTIAL（F62、
  補足では交通成立）、cradle は FAIL（F63）、
  運用者／Tunnel／学習は PARTIAL（F64 候補、Tunnel
  非再帰は未実施）、プレーン切替は PARTIAL でした。
  ED-02b.1／b.2・ML-01a は閉じず、閉じた親はなく
  未決親21件不変です。第26弾の脚と F64 の再現形状・
  キャプチャ一覧はランブックに固定しました。
- **Phase 6 第24弾結果の反映**（未決事項 ED-02）：
  登録簿・互換マトリクス・Phase 6 ランブック
  （日英）に第24弾（2026-12-24、単一VM netns版）を
  判定どおり、格上げなしで記録しました。VPP
  再起動直後初回 apply 脚は PASS（F56 実機解消確認、
  パッチ177：5.1秒で200、configVersion 773→774、
  保険不発、gateway6 なし形状）、kernel multilink＋
  carrier timed は PASS（欠落1発、0.42秒、failback。
  F58 の v4 未存在条件は未再現）、IPv6 steering は
  kernel PASS／AF-XDP FAIL（F60）でした。
  ED-02b.2／ML-01a と ED-02b.1 は閉じず、閉じた親は
  なく未決親21件不変です。
- **WAN gateway が転送デフォルト経路を導出**
  （F60）：既存の gateway＋metric 設定は次回 apply
  からデフォルト経路候補を持ちます（原典互換、
  意図的変更）。運用者 `::/0` は導出候補を抑制せず
  metric で競合し、導出 FRR `ipv6 route ::/0` 形式は
  廃止しました。候補デフォルトは OSPF／BGP へ
  再配布されません。
- **Phase 6 第23弾結果の反映**（未決事項 ED-02）：
  文書のみ。登録簿・互換マトリクス・Phase 6
  ランブック（日英）に第23弾（2026-12-23、単一VM
  netns版）を判定どおり、格上げなしで記録しました。
  VPP 再起動直後の初回 apply 脚は PARTIAL で発見事項
  F56 が継続しました：パッチ175の同一 apply 内 FRR
  再投入が2回発火しても静的経路は VPP FIB に載らず
  （35.8秒で HTTP 502、configVersion 不変）、後の
  apply は200で交通も復旧しました。F56 の根本原因は
  証明済みです——apply 冒頭の `lcp lcp-sync on`
  再投入が linux-cp pair の存在前に走り、pair 作成
  だけでは VPP インタフェースのアドレスが tap へ
  同期されないため tap に connected 経路が無く、
  インタフェース束縛の静的経路が不活性のままでした
  ——パッチ177でコード修正済み、実機再検証は第24弾
  待ちです。AF-XDP では品質再選択が PASS（netem
  delay400 で約15秒で WAN-B へ再選択、解除後約30秒
  で WAN-A へ復帰）、load-balancing が PASS
  （`iperf3 -P 8` で両 label に hits）、ポリシー毎
  override が PASS（絞った側のポリシーだけが移動）
  しました。IPv6 multilink は新規発見事項 F57 で
  FAIL：policy6 matched 113,920／applied 0／
  fallback 113,920 で素の routing のみ、steering は
  効いていません。原典に `gateway6` は無く、v6
  next-hop の供給源は本人の設計判断です。パッチ178
  は steering できないルールを名指しするだけで
  steering は追加しません。kernel multilink 脚は
  新規発見事項 F58／F59 で FAIL（初回 apply が
  未存在 steering table で502、ECMP の `table` argv
  位置不正）。table を事前作成すれば priority／
  swap／品質は動作しました。両方ともパッチ179で
  コード修正済み・実機再検証待ちで、kernel carrier
  timed 脚は未測定です。ED-02b.2／ML-01a と
  ED-02b.1 は閉じず、閉じた親はなく親21件不変です。
- **steering できない multilink ルールを無言にせず
  名指し**（発見事項 F57、未決事項 ED-02）：保存
  インタフェース形状は `addr6` を持つ一方 gateway は
  単一で（静的 WAN では IPv4、原典どおり。原典
  agent・管理・golden master のいずれにも
  `gateway6` はありません）、DIA インタフェースは
  IPv4 の multilink リンクしか描画されず、IPv6
  ルールのラベルはどのプレーンでも IPv6 リンクに
  解決しません。第23弾でその結果が確認されました：
  policy6 は全パケット fallback、kernel 形式は
  `ip -6` rule 自体が入らず、いずれも apply 成功の
  下で無言でした。translator は自 plan 行を監査し、
  分類 family のリンクがラベルの背後に無いルールを、
  ルール・ラベル・宛先・実際に取る fallback を
  名指しして note するようになりました。これは
  IPv6 DIA steering の追加ではありません：v6
  next-hop の供給源（新規保存フィールド、実行時
  発見、その他の形状）は互換性設計判断として未決
  です。translator テストが第23弾形状を VPP・
  kernel・cradle 各プレーンでカバーします。実機
  再検証は未実施です。
- **Phase 6 第22弾結果の反映**（パッチ176、未決事項
  ED-02）：文書のみ。登録簿・互換マトリクス・Phase 6
  ランブック（日英）に第22弾（2026-12-23、単一VM
  netns版）を判定どおり、格上げなしで記録しました。
  carrier timed 脚 P6-09b は PASS：priority 成立
  （ping 双方向、iperf 約303/355 Mbit/s）後、
  `ping -D -i 0.2`＋長尺 iperf3 中の WAN-A carrier
  down で応答中断1.03秒（欠落4発）、label hits は
  WAN-B へ移り WAN-A で凍結、逆向き ping は5/5維持、
  carrier up で約3秒以内に failback——ホスト
  carrier feed（パッチ172〜173）を実機確認しました。
  VPP 再起動脚は新規発見事項 F56 で PARTIAL：
  F51/F53/F55 機構の消滅を確認（初回 apply は
  36.0秒で名前付き応答、10秒タイムアウトなし）
  しましたが、F44 linux-cp 読み戻しで502・
  configVersion 不変でした。watchdog restore と
  2回目 apply は即収束（交通復旧、iperf
  294 Mbit/s）。F56 はパッチ175でコード修正済み・
  実機再検証は第23弾待ち。ED-02b.2／ML-01a 閉鎖は
  主張せず、品質再選択・IPv6・override・
  load-balancing と kernel 脚が第23弾に残ります。
  閉じた親はなく、親21件不変。
- **Phase 6 第21弾結果の反映**（パッチ174、未決事項
  ED-02）：文書のみ。登録簿・互換マトリクス・Phase 6
  ランブック（日英）に第21弾（2026-12-22、単一VM
  netns版）を判定どおり、格上げなしで記録しました。
  AF-XDP multilink 中核再検証は PASS：F52 修正
  （パッチ167）を実機確認（neighbor 未解決からの
  ml-on で再 apply なし、ping 双方向、priority/swap
  の label hits と対向捕捉 egress、iperf 約
  315/364 Mbit/s、ip4-arp resolved シグネチャなし、
  撤回と DIA 復旧クリーン）。F54 参照中 label 削除
  拒否（パッチ169）も実機 PASS。carrier-down は観測
  のみで、パッチ172〜173前は failover 不成立（hits
  は断側に増え続け、carrier up で即復旧）。timed 脚
  は第22弾待ちです。VPP 再起動脚は新規発見事項
  F55 で PARTIAL：F51/F53 機構は消え watchdog
  restore は約38秒で収束し交通も戻りましたが、初回
  apply は backend 固定10秒 job タイムアウトで502
  （2/2）となり configVersion が進みませんでした。
  F55 はパッチ171でコード修正済み・実機再検証は
  第22弾待ちです。ED-02b.2／ML-01a 閉鎖は主張
  しません（carrier timed 脚、品質／IPv6／
  override／load-balancing、kernel 脚が残ります）。
  閉じた親はなく親21件不変です。
- **Phase 6 第20弾結果の反映**（パッチ170、未決事項
  ED-02）：文書のみ。登録簿・互換マトリクス・Phase 6
  ランブック（日英）に第20弾（2026-12-22、単一VM netns版）
  を判定どおり、格上げなしで記録しました。P6-13b kernel
  は PASS：F50 証明書 identity 修正（パッチ164）を実機確認
  （鏡像 CN= identity、両端 ESTABLISHED/INSTALLED、トンネル
  ping/iperf 双方向、ESP カウンタ増加、秘匿再確認、撤回
  クリーン）し、ED-02a.1 の単一VM残件は閉じました。
  ED-02a.1 は VPP⇔VPP 証明書交渉と再配布完全証明（多VM）で
  部分合格のままで、kernel⇔VPP 証明書制限も存続します。
  AF-XDP multilink 中核脚は F52 で FAIL：カウンタと label
  hits は priority/swap 順に動きましたが操舵交通はブラック
  ホールで carrier-down failover も不成立、素 DIA は正常
  （wanNatEnabled=false 逆向き到達もそこで確認）で撤回により
  交通復旧。ED-02b.2／ML-01a は不合格。VPP 再起動脚は
  PARTIAL：F51 の broken pipe は消え（初回 apply は再接続し
  CLI 実行まで到達）、パッチ159の dump 照合再投入が動作し
  watchdog restore は約52秒で収束しましたが、初回 apply は
  F53 インタフェース作成競合で502。F52・F53・F54 はパッチ
  167〜169でコード修正済み・実機再検証は第21弾待ち——記録は
  そちらにあり、本反映では再主張しません。ランブックには
  第20弾のラボ interface-map 命名誤り（AF-XDP drop-in に
  VPP インタフェース名でなくホスト netdev 名）も注意として
  記録しました。閉じた親はなく、件数は親21件で不変。
- **Phase 6 第19弾結果の反映**（パッチ166、未決事項
  ED-02）：文書のみ。登録簿・互換マトリクス・Phase 6
  ランブック（日英）に第19弾の証明書脚と F23 脚
  （2026-12-21、単一VM netns版）を判定どおり記録しました。
  P6-13b は両プレーンとも PARTIAL：生成・保存・秘匿は
  実機合格（RSA-4096、subject=issuer=CN=machineId、鍵0600で
  端末内のみ、backend 保存は公開証明書・期限のみ）、VPP
  local-key 初回投入・再設定と撤回クリーンは証明済みですが、
  交渉は F50 identity 形式のみで失敗しました（kernel 同士
  でも同様。両側 CN= で ESP 付き確立し、証明書・鍵・TS・
  ESP 自体は健全と証明。VPP⇔VPP は未証明）。F50 は
  パッチ164、F51（VPP 再起動後の初回 apply が古い API
  ソケットで失敗）はパッチ165でコード修正済みで、どちらも
  実機再検証待ち——記録はそちらにあり、本反映では再主張
  しません。F23 検知は実機 PASS：稼働中 VPP 下で p6-wan-a を
  再作成すると apply が netdev 名付き HTTP 502 で失敗し何も
  適用されず交通は100% loss、VPP 再起動で xdp_dispatcher が
  同 tag で再付着し2回目 apply で交通が復旧しました。
  検知のみの決定は検証済みとして閉じ、自己回復は決定により
  未実装のままです。任意の `wanNatEnabled=false` 脚は
  未実施（合格条件外）。プレーン切替直後の DIA 初回 apply
  timeout（×2、再 apply で200）は欠陥番号なしの観測として
  記録しました。ED-02a.1 は部分合格のまま（kernel 交渉
  再検証、再配布完全証明、VPP⇔VPP 証明書交渉が残る）。
  ED-02 は開いたまま、閉じた親はなく、件数は親21件で不変。
- **F50 IKEv2 証明書 identity 形式**（パッチ164、
  未決事項 ED-02a.1／P6-13b）：第19弾で生成・保存・
  秘匿は実機証明済みだが、交渉は identity 形式のみで
  失敗しました。カーネル strongSwan は `local.id` 無しで
  証明書 subject から `CN=<machineId>` を提示する一方、
  `remote.id` は裸の machine id（CN のみの証明書に
  含まれない FQDN identity）で描画され、peer config
  不一致／信頼鍵なしで kernel 同士でも AUTH_FAILED。
  両側 `CN=` 形式では ESTABLISHED・ESP ワイヤ確認済み。
  証明書モードの `remote.id` を `CN=<remote-device-id>`
  で描画するよう修正（PSK identity は不変）。VPP は
  両 id とも原典形式のトンネル修飾 fqdn
  （`<machineId>-<tunnel>`）で描画します。F50 前は
  local id が裸で、VPP 対向の鏡像期待と決して一致
  しませんでした。SAN は追加しません：原典の openssl
  コマンド（`-subj '/CN=<machineId>'`、`-addext` 無し）を
  維持し、既存プロビジョニング済み証明書がそのまま
  使え、VPP は subject を照合せず固定証明書ファイルで
  署名検証します。既知の制限として記録します：
  kernel⇔VPP の証明書トンネルは依然交渉できません
  （VPP は修飾 FQDN を CERT ペイロード無しで提示し
  strongSwan は `CN=<machineId>` を期待、その逆も同様）。
  この組み合わせは原典形式ではなく、必要になれば
  本人判断が要ります。コード修正済み・実機再検証待ち：
  P6-13b kernel 交渉、VPP⇔VPP 証明書交渉（多VM）。
  ED-02a.1 は部分合格のまま、親21件不変。
- **IKEv2 証明書プロビジョニング、backend**
  （パッチ163、未決事項 ED-02a.1／P6-13b）：選択肢A
  の backend 半分。apply 時と毎時ローテーション
  掃引が、IKEv2 トンネルを持ち証明書が無いか30日
  ローテーション窓内のデバイスへ
  `get-device-certificate`（360日）をトリガーします
  ——接続中は即時要求、オフラインは queue
  （`IKEv2.jobQueued`）し再接続時の配送で保存・
  再配布。公開証明書と期限は `IKEv2.certificate`／
  `IKEv2.expireTime` に保存し、秘密鍵素材を含む
  応答は拒否して決して反響しません。再配布は再生成
  パラメータ（`ikev2.certificate`＋
  `ikev2.remote-cert-applied`）による二段階
  `modify-tunnel`：responder対向、initiator対向、
  最後に自デバイス（agent は印付き job でフル
  再収束し、ローテーションした自鍵・証明書を
  再読込）。syncgen は対向証明書の隣に
  `local-device-id`（自 machine id）を出すように
  なりました。実装済み・実機脚待ち：P6-13b
  （自生成・保存・期限＋手置き対向証明書との交渉、
  単一VM netns範囲）。再配布の完全証明は両端管理
  （ED-02a.5）待ち。ED-02a.1 は部分合格のまま、
  親21件不変。

- **IKEv2 証明書プロビジョニング、自資格情報描画**
  （パッチ162、未決事項 ED-02a.1／P6-13b）：証明書
  トンネルが両プレーンで自デバイスの資格情報を描画
  するようになりました。カーネル系：swanctl の
  `local.certs = local_certificate_<machineId>.pem`
  （charon が private ディレクトリから対応鍵を読み
  ます。`local.id` は描画せず charon が証明書 subject
  から identity を取り、remote id は証明書 CN である
  裸の machine id——charon が決して照合できない VPP
  形のトンネル修飾綴りではありません）。VPP：
  `ikev2 set local-key <machineId>` plan 行が
  `ikev2_set_local_key`（`string[256] key_file`）で
  端末上の鍵ファイルを投入します（鍵は plan に乗らず、
  撤回は名前付き no-op——上流に unset はありません）。
  local／remote device id の無い証明書モード、空の
  対向証明書（対向未プロビジョニング）は、認証不能な
  profile を描画せず名前付きで変換失敗します。
  プレーン切替後は `swanctl --load-all` 前に状態
  IKEv2 ディレクトリから strongSwan 鏡像を修復し、
  ペア欠落は生成 job を名指しして apply を失敗
  させます。backend のトリガー／保存／再配布／
  ローテーションはパッチ163で続きます。実機検証
  P6-13b は待ちです。

- **IKEv2 証明書プロビジョニング、agent 生成**
  （パッチ161、未決事項 ED-02a.1／P6-13b）：本人決定
  2026-12-21、選択肢A（原典準拠）。agent が原典の
  `get-device-certificate` job（`{days, type: "ikev2",
  new}`）に答えるようになりました。端末上で RSA-4096
  自己署名証明書（`CN=<machineId>`、既定360日）を
  `openssl` CLI で生成します——原典のプログラムと
  引数そのままで、Rust crate 群より選択（ring は RSA
  鍵生成不可、openssl crate は rustls 方針が避ける
  システム OpenSSL リンクを再導入。根拠は
  `edge/agent/src/ikev2cert.rs` に記録、新規 Cargo
  依存なし）。秘密鍵は状態ディレクトリ配下
  （`ikev2/local_key_<machineId>.pem`、
  `local_certificate_<machineId>.pem` の隣）に 0600 で
  書き、カーネル系プレーンでは strongSwan の
  private／x509 ディレクトリへ鏡像します。端末外へ
  出ず、plan にもログ・エラーにも現れません（秘匿
  テスト済み）。backend へ返るのは公開証明書と期限
  のみです。Edge Ansible は全プレーンで `openssl`
  パッケージを導入し、strongSwan と共に
  `/etc/swanctl/private`（0700）を作成します。
  自証明書描画・VPP local-key 投入・backend の
  トリガー／保存／再配布／ローテーションはパッチ
  162–163 で続きます。実機検証（P6-13b）は待ちで、
  脚合格は主張しません。

- **F49 trace 捕捉：VPP 挙動、ping レート受入**（パッチ158、
  未決事項 AG-09）：文書のみ、本人決定2026-12-21
  （プローブ先行）。ピン留め VPP ローカルプローブ
  （VM 未接触）で第18弾 iperf trace 未捕捉の verb 側候補を
  全て排除しました。実機 VPP はメインスレッドのみで
  `show trace` は全スレッドバッファを出し verb は全体を
  素通しします。代替 pg-input ノードでは NAT44 ストリームが
  パケットサイズ（128／1514 B）、レート（200000 pps まで）、
  arm 数（10／100／1000）、途中 arm、二重 arm、確立済み
  セッションの全条件で arm 数ちょうど捕捉しました。
  ethernet-input／ip4-input への arm は捕捉ゼロで
  af_xdp-input が唯一の arm 点です。F49 は高レート／
  フルサイズ転送交通における VPP AF-XDP 入力の捕捉挙動で
  製品欠陥ではありません（af_xdp-input 内部機構は
  ローカル未証明、サンドボックスに af_xdp 不可）。
  AG-09a.1 受入を ping レート捕捉（交通中の実 trace 行、
  無交通空リスト、武装解除）に狭め、レート保証のない
  原典 trace 契約に合わせ、高レート捕捉は保証外と明記。
  AG-09a.1 は第18弾証拠で単一 VM netns 範囲で合格、
  AG-09 は a.2／b で開いたまま、親21件不変。
  コード変更なし。
- **逆向き開始 ping を NAT 意味論として受容**（パッチ157、
  未決事項 ED-02／ED-14）：文書のみ、本人決定2026-12-21。
  第18弾 P6-11b の逆向き開始 ping 遮断（BGP 広告 LAN と
  併存する明示 `wanNatEnabled=True` 下で NAT44 out2in
  `no translation`）は原典 flexiWAN 意味論です。WAN NAT と
  ルーティング広告は独立で、未承諾 inbound は既定で遮断され、
  inbound 到達は明示規則（edgeAccess／portForward／
  nat1to1）でのみ開きます。よって本脚では N/A とし、
  P6-11b 条件を順方向交通＋広告・収束に狭めます。広告
  プレフィックスへの identity mapping 自動追加は
  セキュリティ後退＋原典逸脱として不採用。ED-02d.2／
  ED-14b は第18弾証拠で単一 VM netns 範囲で合格し、
  ED-02・ED-14 は残り脚（DPDK d.3／14c 未実施）で開いた
  まま、親21件不変。`wanNatEnabled=false` の routed-WAN
  確認脚は任意で次弾に同乗可、合格条件ではありません。
  コード変更なし。
- **Phase 6 第18弾結果の反映**（パッチ156、未決事項
  ED-02／ED-14／AG-09）：文書のみ。登録簿と互換
  マトリクスに第18弾の FRR AF-XDP・name-prefix・
  trace 脚（2026-12-20夜、単一 VM netns 版）を判定
  どおり記録しました。P6-11b FRR AF-XDP は PARTIAL
  （F47/F48 修正を実機確認：VPP IF/tap MTU 1500 が
  保存値と手動修正なしで一致、OSPF Full/DR、BGP
  Established、ttl-1 diverted カウンタ増加・
  ip4-icmp-error 不変、カーネル＋VPP FIB 経路、
  順方向 client ping／iperf 529 Mbit/s、2回目 apply
  冪等、撤回クリーン・DIA 復旧。逆向き開始 ping
  のみ未達で NAT44 out2in `no translation` が機構
  確定、通常の NAT 意味論か BGP 広告 LAN との不整合
  かは本人判断事項で欠陥番号なし）で、ED-02d.2／
  ED-14b は合格しません。P6-11d name-prefix は PASS
  （ACL `deny any` 本体を running-config 保持、新規
  NO_MATCH journal なし）で、ED-02e は単一 VM netns
  範囲で合格です。P6-16a trace は PARTIAL（無交通
  `traces:[]` 確認、ping 交通で実 trace・武装解除。
  iperf 高レート交通は verb が `[]` を返し手動
  vppctl でもデータ捕捉なし、新規欠陥候補 F49・
  VPP 捕捉挙動・機構未証明）で、AG-09a.1 は合格
  しません。ED-02・ED-14・AG-09 は開いたまま、
  閉じた親はなく、件数は親21件で不変です。
- **Phase 6 第17弾結果の反映**（パッチ155、未決事項
  ED-02／ED-14／AG-09）：文書のみ。登録簿と互換
  マトリクスに第17弾の FRR 話題一式と trace 脚
  （2026-12-20、単一 VM netns 版）を判定どおり記録
  しました。P6-11a FRR kernel は PASS（IF-OSPF
  のみで G1 実機確認、OSPF Full/DR・BGP
  Established・プレフィックス交換、
  `sendCommunity` 両形式読み戻しで G2 実機確認、
  再配布対向可視性は補完脚で証明し gateway が対向
  自身の形状は不インストール・機構推定の留保付き、
  `get-bgp-status` 実データ・FRR 再起動なし収束・
  2回目 apply 冪等・撤回クリーン）で、ED-02d.1／
  ED-14a は単一 VM netns 範囲で合格です。P6-11b
  FRR AF-XDP は FAIL F47/F48（F46 部品は実機確認し
  BGP OpenSent・OSPF Exchange まで進展。tap MTU
  9000 が保存1500と乖離して対向に DBD 拒否され、
  対向 OPEN は bgpd に届かず——訂正として tap にも
  到達しておらず記録の交錯 tcpdump 帰属は誤りで、
  NAT44 TTL 1 time-exceeded がプローブ証明済み）。
  P6-11d は PARTIAL（route-map 骨格と生成名を両
  プレーンで保持し G3 実機確認、ACL 本体不在で
  NO_MATCH）。P6-16a trace は PARTIAL（静穏窓で
  無交通応答分離も `[]` ではなく、実 trace 返却・
  武装解除確認）。F47＋11d ACL 本体＋16a 空リスト
  形状はパッチ153、F48 はパッチ154でコード修正
  済み、実機再検証は第18弾待ちで判定は格上げ
  しません。ED-02・ED-14・AG-09 は開いたまま、
  閉じた親はなく、件数は親21件で不変です。
- **Phase 6 第16弾結果の反映**（パッチ152、未決事項
  ED-02／ED-14／AG-09）：文書のみ。登録簿と互換
  マトリクスに第16弾の FRR 話題一式と trace 脚
  （2026-12-20、単一 VM netns 版）を判定どおり記録
  しました。P6-11a FRR kernel は PARTIAL
  （`ospf.custom` 経由で OSPF Full/DR・BGP
  Established・プレフィックス双方向交換・
  `get-bgp-status` 実データ・FRR 再起動なしの変更
  収束・2回目 apply 冪等・撤回クリーン。ただし物理
  IF の OSPF 指定は network 行を描画せず（G1）、
  再配布の対向可視性は未証明）。P6-11b FRR AF-XDP
  は FAIL F46（WAN アドレス宛 BGP/OSPF ユニキャスト
  が NAT44 out2in／ip4-local で落ち、OSPF ExStart・
  BGP Connect・対向プレフィックス両 FIB 不在）。
  P6-11d name-prefix は PARTIAL（生成名 `flexiwan-`
  を両プレーンで保持、G3 未定義 route-map 参照を実
  FRR が受理）。P6-16a trace は PARTIAL
  （`af_xdp-input` で実 trace 行、武装解除確認、無
  交通 empty list 未証明）。G2（`sendCommunity` 無言
  脱落）は両プレーンで確認。G1/G2/G3 はパッチ150、
  F46 はパッチ151でコード修正済みですが、実機
  再検証は第17弾待ちで判定結果は格上げしません。
  親項目は閉じず、件数は親21件で不変です。
- **Phase 6 第15弾結果の反映**（パッチ149、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第15弾の
  P6-13e 実機再検証（2026-12-20、単一 VM netns 版、
  クリーン状態から単独実行）を判定どおり記録しました。
  P6-13e VPP ikev2（AF-XDP）は合格（F45 実機解消確認：
  SA 成立、トンネル ping/iperf 双方向、ESP encrypt
  7,181／decrypt 81,585、crypto error 0、ip4-local
  未知プロトコル増加なし、gre0 rx 増加、10.100.0.5
  解決、フルサイズ ping は PTB mtu=1400 の正応答、2回目
  apply 冪等、撤回クリーン・DIA 復旧。新規欠陥なし）。
  ED-02a.2 は単一 VM netns 範囲で残り脚なし、ED-02a.1
  は P6-13b（証明書、本人の判断事項）のみ残り部分合格、
  ED-02 自体は開いたまま（DPDK／cradle／multilink 等の
  他変種）、親項目は閉じず、件数は親21件で不変です。
- **Phase 6 第14弾結果の反映**（パッチ148、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第14弾の
  P6-07b／P6-13e 実機再検証（2026-12-19、単一 VM
  netns 版）を判定どおり記録しました。P6-07b
  AF-XDP QoS は合格（F43 修正の実機確認：DSCP
  EF/AF11 がワイヤに出て ECN 保持、bad チェックサム
  0、skip17 classify hits、policing 区別、arc 順序
  sv-reassembly → policer-classify → dscp-mark →
  nat-pre の読み戻し、撤回・再適用クリーン。逆向き
  NAT44 inbound 開始 ICMP loss は合格条件外として
  記録）。P6-13e VPP ikev2 は F45 で不合格（F44 の
  FRR 再起動競合は部分結果として実機解消確認、SA
  成立、ESP カウンタ増加、crypto error 0、撤回
  クリーンだが、トンネルトラフィックは双方向不達
  ——復号内側 GRE が ip4-local 未知プロトコルで drop
  し復号数と drop 数が一致。機構は証明されパッチ147
  でコード修正済み、実機再検証は第15弾待ち、13e の
  合格は記録しません）。ED-02a.1 は P6-13b（証明書、
  本人の判断事項）のみ残り部分合格、ED-02a.2 は
  P6-13e のみ残り部分合格、親項目は閉じず、件数は
  親21件で不変です。
- **Phase 6 第13弾結果の反映**（パッチ146、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第13弾の
  P6-07b／P6-13e 実機再検証（2026-12-19、単一 VM
  netns 版）を判定どおり記録しました。合格した脚は
  ありません。P6-07b AF-XDP QoS は F43 で不合格
  （qos-on apply 200、dscp-mark ルール投入、marked
  カウンタ増加は確認したが QoS 有効化で
  トラフィックが止まる——SYN 滞留、ping 100% loss、
  WAN キャプチャ0、NAT44 non-SYN／unsupported-ICMP
  増加——DSCP はワイヤに出ず、policing／ECN／
  チェックサム未測定、qos-off 撤回クリーン。機構と
  修正はパッチ144）。P6-13e VPP ikev2 は不合格
  （crypto engine 登録、SA 成立、ESP カウンタ増加、
  crypto error 0、profile／SA 残留なしの撤回
  クリーン——F42 crypto 部分と F39 残留部分は確認
  済みだが脚の合格ではない——しかしトンネル
  トラフィックは双方向不達、F45。F44 の FRR
  watchdog／apply 競合と linux-cp FIB 非復帰は
  パッチ145でコード修正済み）。パッチ144〜145の
  修正は第14弾の実機再検証待ちで、両脚とも合格は
  記録しません。ED-02a.1 は P6-13b（証明書、本人の
  判断事項）のみ残り部分合格、ED-02a.2 は部分合格の
  まま（P6-07b、P6-13e）、親項目は閉じず、件数は
  親21件で不変です。
- **Phase 6 第12弾結果の反映**（パッチ143、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第12弾の
  F38／F40／F39 と F36 機構2の実機再検証
  （2026-12-19、単一 VM netns 版）を判定どおり
  記録しました：F38 は合格（strongSwan 既定
  パッケージ集合が上書きなしで導入され active）、
  P6-13a strongSwan IKEv2 PSK も合格（F40 実機
  確認：SA/CHILD 成立、トンネル双方向
  トラフィック、ESP カウンタ増加、撤回
  クリーン）。P6-07b AF-XDP QoS は F41 で不合格
  （skip-17 classify hits で256バイト offset を
  確認し policing 区別も出るが、DSCP マーキングが
  ワイヤに出ない）、P6-13e VPP ikev2 は F42 で
  不合格（F39 構文・鍵長と IKE/CHILD 交渉は確認、
  ESP は crypto engine error で drop、profile
  撤回残留も継続）。F41／F42 の修正は
  パッチ141〜142でコード修正済み、実機再検証は
  第13弾待ちで、両脚とも合格は記録しません。
  ED-02a.1 は P6-13b（証明書、本人の判断事項）のみ
  残り部分合格、ED-02a.2 は部分合格のまま
  （P6-07b マーキング、P6-13e）、親項目は閉じず、
  件数は親21件で不変です。
- **Phase 6 第11弾結果の反映**（パッチ140、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第11弾の
  F36／F37 再検証と IKEv2 P6-13 脚（2026-12-19、
  単一 VM netns 版）を判定どおり記録しました：
  カーネル逆向き policer（F37）は P6-07c 退行なしで
  合格（low 約21.8 対 high 約54.3 Mbit/s、EF 0xb8、
  AF11 0x28、bad cksum 0）——本弾の合格はこれのみ。
  P6-07b AF-XDP QoS は F36 機構2で不合格（binding
  読み戻し正常、policer-classify は43,752パケット
  処理、classify hits 0）、P6-13e は F39、P6-13a は
  F40 で不合格、Ansible strongSwan opt-in では F38 が
  露出しました。修正はパッチ137〜139でコード修正済み、
  実機再検証は第12弾待ち。P6-13b 証明書
  プロビジョニングは本人の判断事項です。
  ED-02a.1/a.2 は部分合格のまま、親項目は閉じず、
  件数は親21件で不変です。
- **Phase 6 第10弾結果の反映**（パッチ136、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第10弾の
  F32〜F35 実機再検証（2026-12-18、単一 VM netns 版）を
  判定どおり記録しました：F32 合格（裸 interface-map
  キーは警告付き正規化で受理、無効キー・重複キーは
  名指し失敗）、P6-06b AF-XDP LAN-NAT 1:1 合格（F33
  再設計を実機確認——FRR dummy 経路／linux-cp 部分と
  F26 arc 単一確認含む）、P6-07c kernel QoS tc HTB
  合格（F35 修正確認。逆向き policer 観測は F37、
  パッチ135で修正）、P6-07b は F36 で不合格（修正は
  パッチ135、実機再検証は第11弾待ち）。ED-02a.1 は
  IKEv2 未実施で部分合格のまま、ED-02a.2 は P6-07b と
  IKEv2 が残り部分合格のまま、親項目は閉じず、件数は
  親21件で不変です。
- **Phase 6 第9弾結果の反映**（パッチ134、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第9弾の
  LAN-NAT／QoS・プレーン切替結果（2026-12-18、単一 VM
  netns 版）を判定どおり記録しました：P6-06c kernel
  LAN-NAT 1:1 は AF-XDP 脚と同一保存ルールで合格（F30
  修正確認）、AF-XDP⇔kernel プレーン切替は状態手術なしで
  双方向合格（F29 修正確認）。P6-06b は F33、P6-07b は
  F34、P6-07c は F35 で不合格、F32（裸の interface-map
  キーが無言で無効）も記録し、F26 arc 再 attach 確認は
  未到達（解消確認ではない）。F32〜F35 の修正は
  パッチ129〜133でコード修正済み、実機再検証は第10弾
  待ち。F34 の VLAN タグ付き制限と F33 の dummy 経路／
  linux-cp 部分は未プローブのままです。親項目は1件も
  閉じず（21件のまま）、ED-02a.1/a.2 は IKEv2 脚未実施の
  ため部分合格のままです。
- **Phase 6 第8弾結果の反映**（パッチ128、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに第8弾の
  LAN-NAT／QoS 結果（2026-12-16、単一 VM netns 版）を
  判定どおり記録しました：P6-06c kernel LAN-NAT 1:1 は
  カーネル形式で合格（F30 記録。その後パッチ126で保存
  形式をプレーン間統一したため合格は持ち越さず、第9弾で
  再検証）、P6-06b は F27、P6-07b は F28、P6-07c は F31
  で不合格、F29 のプレーン切替詰まり、F26 は未観測
  （解消確認ではない）。F26〜F31 の修正はパッチ122〜127
  でコード修正済み、実機再検証は第9弾待ち。親項目は
  1件も閉じず（21件のまま）、ED-02a.1/a.2 は部分合格の
  ままです。
- **Phase 6 第1〜第7弾結果の反映**（パッチ121、未決事項
  ED-02）：文書のみ。登録簿と互換マトリクスに単一 VM netns
  版の結果（2026-12-13〜16）を記録しました：収束
  P6-01a/b/c と kernel/AF-XDP の転送・IPv6・トンネル脚
  P6-03b/c、P6-04b/c、P6-05b/c/d は合格、P6-02a は
  PARTIAL（バインドと再起動永続化は実証、リンク基準は
  ラボで未達）。親項目は1件も閉じません（21件のまま）：
  DPDK トラフィックは多 VM／実機構成が必要で、cradle、
  multilink、LAN-NAT、QoS、IKEv2、zebra-rs、applications、
  両端管理の各脚は未実施です。

### Added

- **AF-XDP multilink の carrier-down failover**
  （agent＋fwabf プラグイン、パッチ172〜173、未決
  事項 ED-02。2026-12-23本人決定 (a)）：AF-XDP
  プレーンでは VPP の hw link flag がホスト netdev
  の carrier に追随しないため、priority ポリシーが
  carrier 断の WAN へ操舵し続けていました
  （第20・21弾）。agent は適用中 multilink リンク
  のホスト netdev carrier を1秒毎に読み（品質
  モニタの常駐スレッド上、ただし link-quality
  ゲートとは独立。priority／load-balancing でも
  切り替わります）、新規の追加 binary メッセージ
  `fwabf_link_state_set`／CLI `fwabf link-state
  <interface> up|down|clear` でプラグインへ投入
  します（age・鮮度付き dump／読み戻しあり）。
  プラグインは feed が新鮮な間、選択エンジンへ
  `hw_link_up AND host_carrier_up` を供給し、5秒
  鮮度切れでは hw flag のみへフォールバックする
  ため、feeder が死んでも古い状態が固定されず、
  feed の up が hw down を蘇らせることもあり
  ません。対応付けは interface-map（PCI dev_id は
  sysfs 経由）→登録名→AF-XDP netdev リスト／
  `<netdev>/<instance>` 形の順で、解決できない
  対応付け・読めない carrier は名指しで一度警告
  して投入しません。リンク／multilink の撤去で
  投入済みエントリを消去し、apply・agent 再起動・
  VPP 再起動はいずれも1 tick で収束します。DPDK
  は投入しません（hw flag 自体が carrier）。
  kernel／cradle は operstate を既に読みます。
  af-packet ハイブリッドは carrier 挙動の実測まで
  投入しません（ED-18a）。ml-core／agent 単体
  テスト（AND・鮮度・対応付け・遷移・消去）と
  ピン留め VPP 27.02 プローブ（注入：down 投入で
  hits が他方 WAN へ移動、鮮度切れでフォール
  バック、clear で復旧。binary API の
  set/dump/clear を本番 transport で往復）で検証
  済み。実機 timed failover 脚（P6-09b）は第22弾
  待ちで、ED-02b.2 は閉じていません。

- **ED-18a ハイブリッドデータプレーン、手順5:
  文書＋ランブック**（パッチ105、未決事項 ED-18）：
  文書のみで、コードも挙動変更もありません。ユーザー
  ガイドに `vpp-dpdk-afpacket-wan` の2.1.1節
  （`vpp-dpdk`／`vpp-af-xdp`／`kernel` に対する選択
  条件、運用者設定、拒否規則、黙った未スケジュール
  結果の無い硬い失敗挙動、D4 オフロードの帰結——
  オフロード有効、GSO 会計歪み受容——を率直に）、
  互換マトリクスに実装済み対実機検証済みをセル毎に
  明記したハイブリッド列、Phase 6 ランブックに
  P6-22a–e（構築、実装証拠監査、HTB クラスカウンタで
  証明するライブシェーピング、撤回／永続化／再起動、
  D9 受容枠付き対象ハードウェア性能。VM 数値は性能脚を
  合格させません）を追加しました。手順5で ED-18a 実装は
  完了します。実機検証（ED-18a.3–a.5）は待ちで、子項目
  合格は記録しません。
- **ED-18a ハイブリッドデータプレーン、手順4:
  撤回＋ウォッチドッグ**（パッチ104、未決事項
  ED-18）：物理 WAN netdev 上の HTB ツリーは正式に
  再構築管理の収束になりました——旧または新プランが
  名指す全インタフェースの root と ingress qdisc を
  除去してから結果ツリーを再構築するため、QoS
  ポリシー除去はツリーを除去し、データプレーン切替
  離脱は孤児ツリーを残しません。
  `vpp-dpdk-afpacket-wan` へ入る／離れる full 適用は、
  どちらのプランも tc 行を持たない場合でも列挙 WAN
  netdev 全てを収束させ（孤児ツリーは次回 full sync
  を生き延びません）、管理インタフェースは決して
  qdisc 撤去対象にならず、部分的に失敗する再構築は
  適用が硬く失敗する前に前ツリーを復元します。Edge
  Ansible の他プレーン選択再実行は列挙 netdev から
  HTB qdisc を除去し、vfio バインドスクリプトの WAN
  除外はハイブリッドプレーンでのみ描画されるため、旧
  WAN デバイスを `vpp_pci_devices` に再列挙すれば
  vfio 束縛が復元します。VPP ウォッチドッグは保存
  されたハイブリッドプランの af-packet インタフェース
  を名前で期待するようになりました。それ無しに（または
  qdisc バイパス有効／未証明で）戻る VPP は名指し
  `af-packet-unverified` エラー状態であり——不在
  インタフェースと対処をログに名指しし、部分復元は
  試みません——その復帰時に復元が走り、事前検査が
  何かをプログラムする前にバイパス無効を再検証します。
  適用／除去／再適用の冪等性、孤児とプレーン切替の
  収束、部分失敗ロールバック、ウォッチドッグ名指し
  エラー fixture は検証済み。実機の撤回／永続化は
  未検証です（ED-18a.4）。手順1–4着地により
  ED-18a.2 の実装証拠は完了します。子項目の合格は
  記録しません。
- **ED-18a ハイブリッドデータプレーン、手順3:
  QoS HTB 描画**（パッチ103、未決事項 ED-18）：
  `vpp-dpdk-afpacket-wan` では、af-packet WAN
  インタフェースに束縛された QoS ポリシーがパッチ60の
  HTB ツリー（ルートクラス 1:1 は TX レート、リーフ
  クラス 1:10–1:14 は固定キュー順、realtime は
  rate=ceil=TX×limit%、データキューは
  rate=TX×weight/合計・ceil=TX、DSCP キーの u32
  フィルタ、bestEffort がデフォルトクラス）を物理
  netdev 上のホストコマンドとして描画するようになり
  ました。キーイングは VPP の qos egress map が書く
  DSCP で、tc `pedit` 断言は付けず（二重断言は壊れた
  VPP マーキング経路を隠します）、tc ingress qdisc も
  付けません（inbound ポリシングは VPP 維持）。その
  スケジューリング行は適用され数えて落とさず、
  af-packet でないインタフェースに束縛された行は
  数えて開示する従来通りです。apply 時事前検査は
  プランの tc 行も部分適用前に判定します（列挙物理
  netdev のみ——管理インタフェース、tap、VPP 名は
  不可——ingress なし、pedit なし）。本変種に注記で
  数える未スケジュール結果はありません。品質モニタ
  のプローブ確認ではプローブが無マーク（DSCP 0、
  バルクデータの後ろにキューイング）であることが
  判明し、プローブソケットは全プレーンで発信時に
  CS6 をマークするようになりました。変換 golden
  fixture、注記数 assert、vpp-dpdk バイト同一回帰は
  検証済み。実トラフィック下のシェーピング、トンネル
  外側ヘッダマーキング、VPP egress マーキングを
  通ったプローブマークの生存は未検証です
  （ED-18a.3）。
- **ED-18a ハイブリッドデータプレーン、手順2:
  名前解決＋事前検査**（パッチ102、未決事項
  ED-18）：`vpp-dpdk-afpacket-wan` では agent が各 WAN
  インタフェースを dev_id → 物理 netdev → `sw_if_index`
  （`af_packet_dump`）→ VPP 名と解決するようになり
  （`host-<名前>` 綴りを仮定しません）、Edge Ansible は
  `edge_af_packet_wan_interfaces` を agent unit へ渡します
  （`REFLEXION_AF_PACKET_WAN_INTERFACES`）。apply のたびに
  何もプログラムする前に事前検査し、リストと適用設定の
  不一致（type-WAN インタフェースの未列挙、type-WAN でない
  列挙 netdev、管理インタフェースの列挙、空リスト）、列挙
  netdev の不在・admin-down・グローバル IP アドレス保持、
  af-packet インタフェースの VPP 内不在、qdisc バイパス
  有効または無効を証明できない場合、`tc` が netdev に
  応答できない場合は、名指しで拒否します。バイパス証明は
  `show hardware-interfaces` 詳細を読みます——ピン留め VPP
  に `show host-interface` コマンドは無いため、手順1の
  Ansible 起動後検証も同じ証明に訂正しました。HTB ツリー
  描画は依然手順3のため、QoS スケジューリング行は数えて
  落としたまま全プランで開示されます。dump 解析と拒否
  fixture は検証済み、実トラフィックは未検証です
  （ED-18a.3）。
- **ED-18a ハイブリッドデータプレーン、手順1:
  プレーン同一性＋Ansible**（パッチ101、未決事項
  ED-18）：第5のデータプレーン
  `vpp-dpdk-afpacket-wan`（`--dataplane`／
  `edge_dataplane`）は LAN ポートを DPDK に維持し、
  `edge_af_packet_wan_interfaces` に列挙した WAN
  netdev をカーネル所有のまま、VPP が startup exec
  ファイルから作成する af-packet ホストインタフェース
  （`qdisc-bypass-disable`、物理 MAC、単一キュー）で
  接続するため、WAN 送出は tc HTB がスケジュールできる
  カーネル送信経路を通ります。Edge Ansible は、管理
  インタフェースのリスト入り、DPDK と af-packet WAN の
  両方に列挙されたデバイス、空リスト、`dpdk_mode:
  no-pci` を拒否し、各 WAN netdev を準備し（MTU は
  VPP 側もサイズする同一変数
  `edge_af_packet_wan_mtu` から。tso/gso/gro は
  `edge_af_packet_wan_offloads` で明示——本人決定 D4 は
  性能優先で有効のまま GSO 会計歪みを受容。リンク up。
  IP 設定なし）、列挙 WAN デバイスを vfio バインドから
  除外し、VPP 起動後に各 af-packet インタフェースの
  存在と qdisc バイパス無効を検証して、そうでなければ
  playbook を大きく失敗させます。teardown は HTB
  qdisc、作成 exec、ホスト準備を除去し、何も暗黙に
  復元しません。これは5手順中手順1です。HTB ツリー
  描画は手順3のため、本変種の QoS スケジューリング行は
  数えて落としたまま全プランで開示されます。描画と
  拒否 fixture は検証済み、実トラフィックは未検証です
  （ED-18a.3）。
- **SRv6 変換ガードとプレーン排他**（パッチ100、
  未決事項 ED-09）：zebra-rs 制御プレーンの VPP データ
  プレーンでは、apply のたびにカーネル FIB の
  `encap seg6` 経路を検査し、プレフィックスを名指し
  して警告するようになりました。ピン留め VPP の
  linux-nl プラグインには seg6 処理が無く（ピン留め
  ビルドで確認）、linux-cp は当該経路を VPP へ変換
  できないため、従来は黙って落ちていました。apply
  自体は成功します。当該経路はこの設定ではなく
  zebra-rs 自身の SRv6 モデルや運用者由来であり
  （verb にロケータ／SID フィールドは無い）、SRv6 は
  cradle データプレーンの担当です。Edge Ansible は
  再実行時にプレーン排他も収束させます。非 VPP
  データプレーン選択時は既存 VPP（と vfio バインド
  ユニット）を停止・無効化し、制御プレーン選択時は
  もう一方を停止・無効化するため、プレーン切替後に
  cradle-tee と linux-cp（あるいは FRR と zebra-rs）が
  同時にエッジをプログラムすることはありません。
  seg6 境界とプレーン切替の実機検証は Phase 6
  （ED-09a/b）に残ります。
- **LTE/WiFi 向け NetworkManager チャネル**（パッチ99、
  未決事項 AG-11）：管理モデルに `configuration` を持つ
  カーネル所有 LTE/WiFi インタフェースを、素のホスト
  `ip` コマンドではなく NetworkManager（`nmcli`）で
  bring-up するようになりました。WiFi は AP モード接続
  （バンド・チャネル・SSID・WPA/WPA2-PSK・SSID 隠蔽）、
  LTE は GSM ベアラ接続（APN・ユーザー／パスワード／PIN・
  PPP 認証方式・経路メトリック）で、アドレス付けも
  含みます。configuration の無いインタフェースは AG-08 の
  ホスト `ip` 扱いのままで `nmcli` を一切呼ばないため、
  NetworkManager が依存になるのは指定された場合だけです。
  導入は Edge Ansible の opt-in
  `edge_networkmanager=true`（NM が接続を勝手に作らない
  drop-in と、管理インタフェースの unmanaged 化も描画）。
  agent が作成・削除するのは自前の `reflexion-…` 接続
  のみ（状態ディレクトリに 0600 で記録）で、同名の
  運用者接続と管理インタフェース束縛の接続は拒否し、
  PSK／パスワード／PIN は描画もログも出しません。
  数えて注記する縮退：WiFi region（ホスト全体の規制
  ドメイン）と operationMode（バンドのみ）は適用しません。
  検証は変換 fixture と fake-runner 収束テストまでで、
  実 WiFi/LTE ハードウェアの bring-up は Phase 6 検証
  （AG-11a/b）です。
- **cradle multilink 操舵**（パッチ98、未決事項
  ED-08）：cradle データプレーンの multilink ポリシーが
  注記ではなく操舵するようになりました。cradle の転送は
  カーネルポリシー経路を参照しませんが zebra-rs の RIB を
  参照するため、agent は選択したネクストホップを
  zebra-rs 設定文書へ静的経路としてマージします
  （IPv4／IPv6、load-balancing は ECMP、fallback drop は
  `blackhole` 破棄）。適格性・品質モニタ・フェイルセーフは
  kernel 形式と共用し、常駐ループが選択変化時に導出文書を
  再適用します。明記する制限：wan-rx は数えて注記、
  gateway の分からないリンクは操舵不可、実 cradle 転送
  （トンネルリンク含む）は Phase 6 検証で未観測
  （ED-02b.4）。
- **リリースワークフローが VPP プラグインをビルド**
  （パッチ96、未決事項 OP-07f）：GitHub リリース
  ワークフローは、エッジ tarball を宣言付きプラグイン
  skip でパッケージしなくなった。新規
  `scripts/fetch-pinned-vpp.sh` でピン留め VPP の .deb
  一式を取得する（ピンは Edge Ansible の
  `fdio_repo`／`vpp_version`／スイートから読み、各
  パッケージの sha256 をリポジトリ索引と照合し、
  インストールせず抽出）。両 reflexion プラグインを
  それに対してビルドするため、リリース tarball の VPP
  プレーンは LAN NAT／multilink を最初から備える。
  ピン留め daily がリポジトリから消えた場合は、
  プラグイン無しで黙って出荷せずリリースを名指しで
  失敗させる。検証はローカル通し（実取得・プラグイン
  ビルド・パッケージング・manifest／チェックサム
  確認）と取得失敗モードの fixture テストまでで、
  ワークフロー自体は GitHub 上で未実行（OP-07a）。
- **パケットトレースと zebra-rs BGP 状態**（パッチ95、
  未決事項 AG-09）：agent の `get-device-packet-traces` が
  VPP データプレーンで原典 agent の vppctl トレース手順を
  実行するようになった（接続方式毎の入力ノード、
  `packets`／`timeout` は backend のチャネル待ちの内側に
  制限、収集後にトレースを clear。トレースできない VPP は
  名指しエラー、非 VPP 面は空リストのまま）。
  zebra-rs 面の `get-bgp-status` は常時 `{}` ではなく
  `vtyctl vtysh` 経由で読む（JSON 形式、テキスト表
  フォールバック）。検証はフェイク runner の単体テスト
  までで、各 VPP 接続方式と実 zebra-rs セッションでの
  実機再テストは Phase 6 の作業として残る
  （AG-09a.1/a.2/b）。
- **デバイストークンローテーション**（パッチ94、Phase 6
  発見事項 F10）：`POST /api/devices/{id}/rotate-token`
  （reflexion 独自操作。原典には無い）で、デバイスを
  削除せずにチャネルトークンをローテーションできる。
  backend が pending トークンを生成し、認証済みデバイス
  チャネル経由でのみ配送する——接続中は即時、オフライン
  は次回接続時——agent が原子的に永続化してそれで
  再接続し、その再接続時点で旧トークンが失効する。
  完了までは旧トークンが使用可能なまま（文書化した
  重なり。即時遮断は承認取消／削除）。デバイス
  ドキュメントは `deviceToken` を含まなくなり、汎用
  デバイス更新で資格情報フィールドは設定できず、
  ローテーション応答はメタデータのみ。フロントエンドの
  デバイス画面に確認付きローテーション操作を追加。
  ユーザーガイド 5.6節参照。contract・agent・
  エンドツーエンドテスト（接続中・オフライン両
  ローテーション、旧トークン拒否）で検証。実 VM
  デバイスのローテーションは第2弾の作業。
- **name-book 安全性＋明示インタフェースマップ**（パッチ93、
  Phase 6 発見事項 F11）：カーネル系インベントリ自動シードは
  不在レコードだけを埋め、手動レコードを上書きしなくなった
  （ラボの `pci:… -> p6-…` シードは実 NIC がカーネル不可視の
  間だけ生き残っていた）。sysfs から dev_id を導出できない
  ラボ veth ペアは、文書化した
  `REFLEXION_INTERFACE_MAP=dev_id=name,…` 環境変数で束縛し、
  agent 起動時に手動レコードとしてシードする。管理
  インタフェースを名指しするマッピングは拒否、不正な値は
  起動時に明示失敗。ユーザーガイドの状態表に
  `name-book.json` を追加。
- **peer + PSK トンネル**（パッチ92、Phase 6 発見事項 F9）：
  apply 生成が `encryptionMethod: "psk"` の peer トンネルを
  拒否しなくなった。原典は peer トンネルを IKEv2 でしか
  作らないため、plain peer への GRE+xfrm は第2デバイス文書に
  偽装するしかなかったが、peer 形式でもデバイス形式の
  保存キー形状（トンネルドキュメントの `tunnelKeys`、無ければ
  apply 時に生成・永続化）と同一の導出 /31・SPI・
  アルゴリズム（aes-cbc-128 / sha-256-128）で生成する。
  plain peer は apply 後に読み戻した導出値で設定する。
  実脚は Phase 6（P6-05d）のまま。
- **トンネル作成**（パッチ91、Phase 6 発見事項 F8）：
  `POST /api/devices/apply` が原典の `tunnels` メソッドを実装
  （サイト間 full-mesh／hub-and-spoke、パスレーベル対応付け、
  組織の暗号方式。peer トンネルは原典どおり既定 IKEv2）。
  apply 生成が消費するトンネルドキュメントを作成し、関係する
  全デバイスへ適用する。明記した拡張として
  `meta.encryptionMethod` によるトンネル毎の方式上書き
  （原典では表現できない plain-peer VXLAN/PSK 脚）と
  `advancedOptions.routing: "static"`。フロントエンドの
  トンネル画面に最小の作成フォームを追加。golden master
  乖離なし（`DeviceCommand.method`/`meta` はスキーマ上
  自由形式）。実トンネル脚は Phase 6（ED-02）のまま。
- **検証クローズ基準：変種毎のサブ番号付け**（パッチ83）：
  Phase 6 ランブックと未決事項登録簿（日英）にクローズ規則——
  必須変種の部分集合では項目は閉じない——を明記し、必須の
  データプレーン／制御プレーン／その他の形態（kernel、
  VPP+AF-XDP、VPP+DPDK、cradle、FRR と zebra-rs）毎に、
  各自の合格状態を持つ文字付きサブ項目を設けました。N/A は
  理由の記録がある場合のみで、結果テンプレートはサブ項目毎
  1行です。監査では、ML-01 が veth 上 vpp-af-xdp 単独で閉じる、
  ED-02a が LAN-NAT/QoS/IKEv2 脚や AF-XDP/cradle 脚なしで
  閉じる、P6-15 がデータプレーンを名指ししていない、等の
  単一変種クローズの抜け穴を塞ぎました。文書のみで、検証
  主張は変わらず、未決は親項目21件のままです。
- **Phase 6 検証ランブック**（`docs/phase6-validation-runbook.ja.md`、
  日英、パッチ81）：保守者の VirtualBox ラボ向けの順序付き実
  トラフィックテスト手順（P6-01〜P6-21）。トポロジとアドレス計画、
  合否基準、採取ヘルパー（`scripts/phase6-evidence.sh`）付きの証拠
  規律、安全／スナップショット点、結果記録テンプレートを含み、
  実機待ち登録簿項目の全件をカバーします。準備のみで、Phase 6 の
  実行はまだ無く、検証主張は変わりません。
- **Phase 6 単一 VM 版**（ランブック第12節＋
  `scripts/phase6-netns.sh`、日英、パッチ82）：同じ P6-01〜P6-21
  手順を1台の VM に適応——クライアント／対向は veth ペア上の
  network namespace、`tc netem` 劣化で multilink 品質再選択脚を
  blocked 解除、テスト毎のそのまま／適応／ハードウェアのみ対応、
  4 vCPU 向け CPU 指針。DPDK トラフィック脚と性能数値は依然
  ハードウェアか第2 VM が必要です。準備のみで、検証主張は
  変わりません。
- **管理 backend**（`backend/`、Apache-2.0）：golden master
  （`reference/golden-master.yaml`、リビジョン
  `6.5.1-reflexion.1`、155操作・100パス・171スキーマ。
  flexiWAN v6.5.1 の aikonlee fork 由来）に対する flexiManage
  Northbound REST API の Rust 再実装。全155操作を実装し、上流
  OpenAPI が記述しない挙動（ログインは `POST /api/users/login`、
  JWT は `Refresh-JWT` 応答ヘッダ、`APIKEY` ヘッダ単独は認証に
  ならない）を含みます。生成 OpenAPI（157操作。差の2件は
  reflexion のデバイスチャネル操作）は CI で golden master と
  diff し、乖離はすべて理由付きで
  `backend/openapi-deviations.yaml` に記録します。
- **デバイスチャネル**：`POST /api/connect/register` での登録、
  WebSocket チャネル（TLS 設定時は WSS）、`{entity, message,
  params}` のジョブ語彙、`sync-device` リクエストセットモデル、
  原典 agent の zlib+base64 応答形式（`compressed: 1`、
  8192文字チャンク分割）を形状そのままに再現。agent の提示
  プロトコル版数は `6.5.1`。
- **ストア**：PostgreSQL＋JSONB、または組み込み SQLite
  （同梱 libsqlite3、ホスト依存なし）の単一バイナリ形態。
  1つの `Store` 型が両方を担い、契約・E2E スイートは両方で
  通過します。SQLite 形態は初回起動でファイルを作成し、WAL
  モードで動作し、上限を明示して負荷実測済みです（次項目）。
- **SQLite 単体形態の検証**（backend＋管理 Ansible、BE-05）：
  再実行可能な負荷ハーネス（`backend/examples/load_harness.rs`）が
  原典の30秒統計周期と定常状態の履歴ドキュメントで組み込み形態を
  実測しました。250台は余裕、500台は取り込み単体まで、運用者
  読み取り混合負荷はその間で飽和し、500台超は未実測で
  PostgreSQL が明示された経路です
  （`docs/sqlite-standalone.ja.md`）。実測の発見も同じ変更で
  修正しました：統計ドキュメント書き換えは同時4件＋busy timeout
  30秒に制限（無制限形は同期100台ラウンドで欠落し、500台で
  メモリ枯渇）、無いデータベースファイルは初回起動で作成し、
  fork の `statsPollPeriod` キーを効かせました。SQLite 形態の
  オンラインバックアップ／復旧は文書化し訓練実行済みです
  （ユーザーガイド5.5節）。管理 Ansible は SQLite 分岐で
  `sqlite3` CLI を導入し、ユニットは `UMask=0077` を設定します。
  PostgreSQL 比較は実行していません（実測 VM に無く、ハーネスは
  対応しています）。
- **backend TLS**：原典の証明書設定キーによるネイティブ HTTPS
  （axum-server＋rustls）。証明書設定時は HTTP から HTTPS へ
  リダイレクトし、読めない証明書は黙って劣化せず起動を
  失敗させます。
- **管理 frontend**（`frontend/`、Apache-2.0）：Web（wasm）と
  デスクトップで1つの Dioxus コードベース。共有 api-client
  クレートを使用。全 API 表面のリソース画面、緩い型の
  コレクション（ポリシー、IPsec ピア、アプリ識別、VRRP
  グループ、ジョブ、app store、請求書）向けフィールド単位
  エディタ（未モデルフィールドを編集の往復で verbatim に
  保持）、3つの管理ダッシュボード（ネットワーク接続性、
  世界地図、トラフィック PPS/BPS）。世界地図はタイル
  サービスも海岸線データセットも無い自己完結の座標プロットで、
  UI に明記します。デスクトップビルドは CI でコンパイル
  確認のみで、梱包・実行は未実施。モバイルは先送り（FE-01）。
- **API クライアント**（`api-client/`、Apache-2.0）：golden
  master 全155操作に型付きメソッドを持つ手書き Rust
  クライアント（自由形式ボディは `serde_json::Value` のまま、
  `docs/api-client-coverage.md` に untyped-by-spec と明記）。
- **エッジ agent**（`edge/agent/`、AGPL-3.0-or-later）：登録と
  デバイスチャネル、backend リクエストセットからエッジプラン
  への変換層、エッジ設定の単一書き手である sync エンジン
  （差分適用＋full-sync フォールバック、前回適用済み設定への
  ロールバック、VPP バイナリ API 適用、FRR vtysh 適用、
  読み戻し付き zebra-rs YAML 適用）。原典 agent のローカル
  Web UI（ログイン／セッション、Home / Troubleshoot /
  Advanced、安全範囲 auto-fix 付き System Checker、backend と
  同じ証明書方式の任意 HTTPS）と `fwagent` CLI パリティ、
  `configure` ツリーの router 分岐、ライブ `cli` 注入、
  設定毎の処分付きデーモン `-c`/`-d` 設定ファイル、診断
  ダンプを再現。接続回復ウォッチドッグは sync エンジン経由で
  前回適用済み設定へロールバックします（原典の
  netplan/autosense/再起動の段に相当物は無く、逸脱として
  記録）。applications はハイブリッド形態：monitorntop 型は
  ホスト常駐（agent はライフサイクルと tap 配線、PF_RING/
  ntopng はホスト側）、remotevpn 型アドオンは Docker
  コンテナ。LTE/WiFi インタフェースは本人の決定でカーネル
  委任——agent はモデムツールを持ちません。
- **選択式プレーン**：制御プレーンは FRR（vtysh）または
  zebra-rs（YANG 形状 YAML）。データプレーンは VPP+DPDK
  （既定）、VPP+AF_XDP、カーネル FIB、cradle-rs eBPF
  （zebra-rs 必須）。組み合わせマトリクスと組み合わせ毎の
  状態は `docs/compatibility.ja.md` にあります。カーネル系
  描画は VXLAN、GRE+xfrm トンネル、strongSwan 経由 IKEv2、
  nftables NAT/firewall、tc HTB QoS をカバー。VPP 系では QoS
  分類・DSCP マーキング・inbound ポリシングを適用し、
  outbound 階層スケジューリングは適用せずプラン注記に計数・
  開示します——上流 VPP に HQoS 相当が無く、再移植は検討の
  上で見送りました。
- **multilink**（`edge/ml-core/`＋`edge/vpp-plugin-multilink/`、
  AGPL-3.0-or-later）：flexiWAN の非公開 fwabf プラグインの
  オープンな再実装——サービスクラス毎要件プロファイル
  （既定値は ITU-T G.1010 由来、実行時差し替え可能）に対する
  SLA 閾値適格性、ヒステリシス、best-effort フォールバック、
  ICMP 品質プローブ、fwabf 互換 CLI とバイナリ API。原典に
  無い意図的な拡張が2つ：IPv6 multilink（原典は IPv4 のみ）と
  ポリシー毎品質要件オーバーライド（原典のポリシーモデルに
  数値閾値が無い）。カーネルプレーンでは同じポリシーが
  agent 専有 `ip rule`／テーブルで経路レベル操舵されます
  （load balancing は ECMP フローハッシュ、意味差を開示）。
  cradle には操舵面がまだありません（ED-08）。プラグインの
  制御プレーン・CLI・バイナリ API 往復は VPP 26.06 とピン
  版数 27.02 daily に対してライブ確認済み、実トラフィック
  下のパケット挙動は未（ML-01）。
- **LAN-NAT 1:1 プラグイン**（`edge/vpp-plugin-lannat/`、
  AGPL-3.0-or-later）：fork 専用の `nat44_1to1_*` 意味論を
  自前 VPP プラグインとして再実装。両ピン版数 VPP ツリーで
  ビルド＋ロード確認済み、実トラフィック下の変換は Phase 6。
- **アプリケーション識別**：原典のルールモデル（宛先規則、
  カテゴリ、サービスクラス0〜15、重要度）を、原典のタグ付けが
  fork VPP 内部属性依存のため、reflexion 自前の機械の中の
  分類→DSCP マーキング→QoS ループとして実装。FQDN ルールと
  一部の `trafficId` 参照は展開せず計数・開示します。
- **リンクモニタ、Edge Loopback、ネットワークヒーリング**：
  半構築またはマーケティング名の原典機能3件を補完・正直に
  スコープ——リンクモニタ定義をデバイスへ配信し fork の形状で
  報告、Edge Loopback を全プレーンで原典の OSPF 広告付きで
  描画、ヒーリングは品質／リンク信号に対する opt-in・
  ポリシー駆動の agent 側エンジン（クールダウン、試行上限、
  監査付き、修復は sync エンジン経由のみ）。
- **デプロイの足場**：Ubuntu 26.04 ホスト向け Edge Ansible
  （本人の VirtualBox VM で 2026-12-05 に初回実地：ピン版数
  VPP と FRR が稼働、backend と agent が登録・適用）、管理
  Ansible、aikonlee 参照環境 Ansible。インストール媒体、
  仮想アプライアンスイメージ、デバイス更新機構はまだ無く
  （OP-07〜OP-09）、reflexion 自体のデプロイ先は未決定
  （OP-01）。
- **ライセンス配置**：SPDX 1行ヘッダ付きのコンポーネント毎
  ライセンス——backend/frontend/api-client/ansible/docs は
  Apache-2.0、agent/ml-core/VPP プラグインは
  AGPL-3.0-or-later。監査は `LICENSING.md`。セキュリティ報告は
  非公開で受けます（`SECURITY.md`）。
- **ドキュメント用スクリーンショット**（`docs/images/`）：
  管理フロントエンドと agent ローカル UI の12画面を
  1440×900 統一ビューポートで撮影したセットで、
  ユーザーガイド（日英）から参照します。架空データのみの
  ローカルデモスタックに対する撮影で、ガイドの該当箇所に
  その旨を明記しています。
- **リリース配布**（`scripts/package-release.sh`、
  `.github/workflows/release.yml`）：`vX.Y.Z` タグで版数付き
  tarball 2点——管理（backend バイナリ＋フロントエンド静的
  バンドル）とエッジ（agent バイナリ）、いずれも
  `x86_64-unknown-linux-gnu` で glibc 下限 2.39——を
  `SHA256SUMS` と GitHub ビルド来歴アテステーション付きで
  ビルド・公開し、本ファイルの該当版数節をリリースノートと
  する GitHub Release にします。`workflow_dispatch` の
  ドライランは同じ成果物を公開なしでビルドします。
  パイプラインはローカルで通し検証済みですが、GitHub 上では
  まだ実行されておらず、リリースのタグもまだありません。
  インストール媒体と仮想アプライアンスイメージは未決のまま
  です（OP-07、縮小）。
- **ベアメタル・エッジ対象**（`ansible/edge/`、ユーザー
  ガイド2.3節）：`edge_target: baremetal` opt-in と、導入前に
  走る管理インタフェース保護チェック（管理インタフェースの
  指定・アドレス・WAN/LAN/AF_XDP/DPDK 全リストへの不在を
  要求、vfio noiommu は明示的 override 無しでは拒否）、
  teardown での DPDK NIC のカーネルドライバへの復帰、
  ハードウェア・NIC 計画・インストーラ・シリアルコンソール・
  初回確認・復旧を扱う導入ガイド。検証はフィクスチャ
  （拒否ケース含む）までで、ベアメタル実行はまだありません
  （OP-08、その検証へ縮小）。
- **agent 自己アップグレード**（agent＋backend＋
  `ansible/edge/`、ユーザーガイド5.4節）：`version`＋`sha256`
  を載せたアップグレードスケジュールは、原典の
  `upgrade-device-sw` ジョブを、認証済みデバイスチャネルで
  ピン留めしたチェックサム付きでキューします（信頼の錨。
  リリースホストはバイトを供給するだけ）。agent は予定時刻
  （ジッタ付き）にエッジ tarball をダウンロードし、
  チェックサム不一致と強制なしダウングレードを拒否し、
  版数付きレイアウトの `current` シンボリックリンクを
  差し替え、systemd が起動に使う launcher が新バイナリを
  backend 再接続でヘルスゲートします——起動時クラッシュや
  再接続タイムアウトでは `previous` へ自動ロールバック。
  試行と結果は `upgrade.json`、ローカル UI、統計応答に監査
  記録されます。agent／backend 互換ウィンドウ（同じ
  マイナーは自由、移行中は1マイナー違いまで）は
  `docs/compatibility.ja.md` に記載。検証はローカルの
  フェイクリリースサーバ相手（正常系、チェックサム／
  ダウングレード拒否、クラッシュ／タイムアウト
  ロールバック、スケジュール）までで、実デバイスでの
  アップグレードはまだなく、ホスト OS アップグレードは
  未決のままです（OP-09、縮小）。

### Fixed

- **開示noteがapply応答に届くよう配線**（F81）：plan noteが
  agentのsync report（`message.sync.notes`）に乗り、noop再apply
  含む全収束モードで返ります。backendはsyncgenの計数劣化の後に
  合流して`lastAppliedConfig.notes`へ保存し（不在は空、存在するが
  解釈不能は名指し失敗）、frontendとローカル`configure`面が原文
  表示します。cradleのfirewall／LAN-NAT／masquerade／tunnel／QoS
  note文言を第35弾測定（描画されるが未執行／fail-open／F79開示
  制限、masquerade単独は開示＋様子見）に是正しました。実機再検証は
  第36弾です。

- **cradle bridge SVIアドレスをzebra-rs文書へ
  描画**（finding F74、未決事項 ED-02）：第31弾で
  NDはbridgeアドレスから応答する一方、SVI宛
  echo／ARPが両ファミリとも0/5でした。SVI
  アドレスはhost commandのみでzebra-rsの視界に
  無く、cradle L2段がlocal entryを導出せずSVI
  unicastをkernel local delivery前に消費した
  ためです。bridge interface entryに
  `ipv4/address`と（ある場合）`ipv6/address`を
  追加しました。ピン留めzebra-rs 26.12.4が
  ローカルプローブで受理・読み戻し一致した形
  です。host address commandは、文書アドレス
  単独でSVI交通が実機証明されるまで第二の
  所有者として残します。datapath配送は実機
  未証明で、閉じる項目はなく未決親21件不変です。

- **tc teardown が ingress と並んで clsact も
  削除します**（agent、未決事項 ED-02、発見
  事項 F69）：cradle の punt フィルタは clsact
  qdisc を入れますが、teardown は root と
  ingress しか削除しておらず、clsact が
  `ffff:` hook を占めると ingress 削除が名前
  不一致で拒否され、初回 cradle apply 以降の
  全 apply が502になりました（復旧・撤回含む、
  第28弾）。teardown は root・ingress・clsact
  を試行し、種類不一致は ingress／clsact
  削除の正確な形状の場合のみ冪等として
  分類します。実機再検証は第29弾待ちです。
  閉じる項目はなく未決親は21件のままです。
- **cradle の multicast／broadcast punt フィルタ**
  （agent、未決事項 ED-02、発見事項 F68）：cradle
  の eBPF datapath には ND／multicast punt が無く、
  転送 FIB に `::/0` があると solicited-node
  multicast 宛の neighbor solicitation が WAN
  nexthop へ転送され、冷状態 IPv6 が開始できません
  でした（第27弾）。plan は tc flower フィルタを
  描画して IPv6 multicast、IPv4 multicast と
  broadcast を kernel stack へ punt しますが、
  第28弾でこの形状では実効しないことが判明
  しました。cradle TC は clsact filter より前に
  走る tcx link attach のため flower は NS に
  届きません（一致条件ではなく順序の問題。
  bpftool による確定は第29弾待ち）。F68 は
  未解消のままで、上流 datapath の punt が
  本筋です。閉じる項目はなく未決親は21件の
  ままです。
- **cradle 転送が `fwd` VRF へ移りました**
  （agent、未決事項 ED-02、発見事項 F66）：cradle
  候補は default VRF で管理 DHCP／RA デフォルトに
  admin distance で負けて FIB に載りませんでした
  （第26弾）。転送インタフェース、bridge SVI、
  static／OSPF／BGP、候補・steering merge は転送
  VRF へ描画し、管理は default VRF に残ります。
  apply は VRF が実際に上がったことを `show vrf`
  で検証し、学習 gateway observer は VRF table も
  読み、AF-XDP から cradle への切替では残留 XDP
  プログラムを detach します。per-VRF OSPF の
  redistribute／cost と BGP RD／RT の制限は無言
  ではなく注記します。実機再検証待ちで、閉じる
  項目はなく未決親は21件のままです。
- **DHCP は IPv4 アドレスだけを抑制し、学習
  gateway には connected 被覆が必要になりました**
  （agent、未決事項 ED-02、発見事項 F67）：DHCP WAN
  は静的から DHCP への切替で静的 addr6 を失い、
  connected 経路の裏付けが無い学習 DHCP デフォルト
  が勝利して未解決 adjacency でブラックホールして
  いました（第26弾）。静的 IPv6 アドレスは DHCP
  インタフェースでも描画され、学習 gateway は
  connected 経路が nexthop を覆うまで名指し注記
  付きで保留されます。実機再検証待ちで、閉じる
  項目はなく未決親は21件のままです。
- **AF-XDP の carrier 除外が interface-map 経由で
  解決するようになりました**（agent、未決事項
  ED-02、発見事項 F65）：デフォルト経路 observer は
  carrier を sysfs だけで解決していたため、明示
  interface-map で橋渡しされた候補は linux-cp tap
  へフォールバックし、carrier down でも除外され
  ませんでした（第26弾、約33秒ブラックホール）。
  multilink carrier feed と同じ解決記録
  （interface-map と AF-XDP 一覧形式）を共有します。
  実機再検証待ちで、閉じる項目はなく未決親は21件
  のままです。
- **carrier 除外と link-monitor 降格が作動する**
  （agent、未決事項 ED-02。発見事項 F61）：第25弾
  では overlay の変化（carrier down、monitor 判定、
  学習 gateway）が記録されても再収束しませんでした
  ——sync engine の空 diff Noop が再収束要求を吸収し、
  VPP 系 carrier の読み先もリンクに追随しない
  linux-cp tap だったため、carrier down の WAN が
  約19〜21秒交通をブラックホールしました。専用の
  runtime 再収束経路がターゲットロック下で適用済み
  プランから候補を収束させ（単一書き手。失敗時は
  通常の full sync へ格上げ）、carrier は物理
  netdev から読みます。実機再検証は第26弾待ちで、
  閉じる項目はなく未決親21件不変です。
- **kernel 初回 apply が未作成の転送用 table 199 で
  落ちない**（agent、未決事項 ED-02。発見事項
  F62）：第25弾の kernel 初回 apply を502にした
  未存在テーブルの読みを、multilink 帯域テーブルと
  共有する分類器で空状態として扱います。その他の
  読み失敗は従来どおり名指しで失敗します。実機
  再検証は第26弾で未存在状態から行います（flush
  では table は消えないため、再起動か明示消去で
  条件を再現します）。
- **zebra-rs 読み戻しが native YAML 形式になり、
  拒否文書は名指しで失敗し、ピンは 26.12.4 へ**
  （agent、ansible、未決事項 ED-02。発見事項
  F63）：第25弾の cradle 失敗は版差ではありません
  でした——`vtyctl vtysh -c show running-config`
  は zebra-rs 26.12.1・26.12.4 とも CLI brace 形式
  を返す（両版実物プローブ）ため YAML 行検証は
  通るはずがありませんでした。zebra の両書き手は
  `show running-config yaml` を読み戻します。
  `error reply:` の apply 結果は vtyctl の終了
  コード0で素通りせず名指しで失敗します。BGP
  再配布は拒否される `kernel` の代わりに
  `connected` を描画するため、FRR 形式と違い
  kernel 経路は再配布されません（明示した制限）。
  Ansible のピンは zebra-rs 26.12.4 へ移り
  （26.12.1 は apt インデックスから消失）、同一
  URI の直接 deb フォールバック、SHA256 検証、
  apt hold を備えます。実機再検証は第26弾待ちで、
  閉じる項目はなく未決親21件不変です。
- **kernel multilink の初回 apply が未作成の
  steering テーブルで落ちず、kernel
  load-balancing が正しい ECMP 経路を描画する**
  （agent、未決事項 ED-02。発見事項 F58／F59）：
  Phase 6 第23弾では kernel multilink の初回
  apply が502となりました。agent が自帯域
  テーブルを作成する `replace` より前に
  `ip route show table 200` で読み、iproute2 は
  未存在テーブルの読みを空ダンプではなく失敗
  （`Error: ipv4: FIB table does not exist.`、
  終了コード2。iproute2 6.1.0 で両ファミリを
  ローカル実測）で返すためです。この失敗だけを
  自帯域テーブルについては空状態として読み、
  その他の読み失敗は従来どおり apply を失敗
  させます。あわせて load-balancing（ECMP）形式が
  `table 200` を `nexthop` 節の後に置いており
  iproute2 に拒否されていた（`"nexthop" or end
  of line is expected instead of "table"`）ため、
  NODE_SPEC の一部である `table` を全形式
  （単一ホップ／ECMP／blackhole）で prefix の
  直後に置くよう修正しました。両方の iproute2
  挙動を模した fake kernel で単体検証済み、
  実機再検証は未実施です。
- **VPP 再起動直後の初回 apply が linux-cp ペア作成後に
  tap アドレスを同期する**（agent、未決事項 ED-02。
  発見事項 F56、機構訂正）：第23弾でパッチ175の
  読みは否定されました——apply 内 FRR 再投入が2回
  とも発火しても静的経路は VPP FIB へ届かず
  （502、configVersion 不変）、FRR 再投入は収束
  トリガーではなく、tap アドレス／接続経路が既に
  カーネルにあるという主張も誤りでした
  （インタフェース束縛経路は経路 pre-flight の
  解決検査を素通りするため、何も証明していません
  でした）。第21／22弾の VPP ジャーナルが真の
  機構を証明します：apply 冒頭の
  `lcp lcp-sync on` 再投入（F21）は再起動直後の
  初回 apply では linux-cp ペアがまだ存在しない
  時点で走り、ペア作成だけでは VPP インタフェース
  のアドレスは tap へ同期されません——
  `pair create` の後、初回 apply の間
  `set_interface_addr` は一度も現れず、
  `sync_state`／`set_interface_addr` の一斉出力は
  次の apply（watchdog restore／2回目 apply）の
  冒頭再投入で初めて現れ、その apply は直後に
  収束します。それまで tap に接続経路は無く、
  インタフェース束縛の静的経路は zebra で inactive
  のままカーネルへ入らず、linux-cp が FIB へ
  コピーするものもありません。FRR 行の否定＋再追加
  では inactive な nexthop は治りません。apply は
  今や plan の CLI セクションがペアを作成した後、
  MTU 収束とルーティング適用の前に
  `lcp lcp-sync on` を2回目として再投入し、
  restore が2回目で行っていた同期を初回 apply の
  中で実行します。パッチ175の読み戻し内 FRR
  再投入（上限付き）は、カーネル経路イベントの
  真の取りこぼしに対する保険として残ります。
  単体検証済み（全 VPP プレーンで `lcp create` を
  挟む再投入順序、kernel／cradle は不触）。
  実機再検証は第24弾再起動脚待ち。
- **VPP 再起動直後の初回 apply が linux-cp 同期失敗で
  落ちず、不足静的経路を FRR へ再投入する**
  （agent、パッチ175、未決事項 ED-02。発見事項
  F56）：第22弾では再起動直後の初回 apply が F53
  preflight を待ち切り、FRR 適用にも成功した
  （tap アドレス／接続経路は既にカーネルに存在）
  のに、静的経路が30秒の読み戻し予算内に VPP FIB
  へ届かず、apply は502・configVersion 不変と
  なりました。watchdog restore（その apply が
  transport を解放した後に開始。apply との競合は
  否定）と2回目 apply は即収束し、FRR 設定の
  再投入が収束トリガーであることが証明され
  ました。linux-cp が再起動の混乱でカーネル経路
  イベントを取りこぼしたのか、コピーが予算より
  遅いだけかはローカルでは区別できません
  （cap_net_admin／netns が無く linux-cp を
  プローブ不可）。FIB 読み戻しは今や不足経路を
  自ら再投入します——予算の1/3と2/3時点で
  plan の FRR 行を検証付き vtysh 経路で否定＋
  再追加、最大2回、名前付きで記録——そのまま
  ポーリングを続けます。高速経路（初回ポールで
  経路あり）は不変です。予算終了時も不足なら
  従来どおり名前付き失敗で、再投入試行を明記
  します（F44／F56）。単体検証済み（再投入後に
  収束、上限回数後に名前付き失敗、経路ありでは
  再投入なし）。実機再検証は第23弾再起動脚待ち。
- **デバイス job タイムアウトを原典値へ復帰**
  （backend、パッチ171、未決事項 ED-02。発見事項
  F55）：デバイスチャネルの待ちは全て根拠のない
  固定10秒だったため、VPP 再起動直後の初回 apply
  （インタフェース作成待ち preflight＋全再投入。
  第21弾では約38秒で収束）が、agent が収束しても
  HTTP 502 `device did not respond in time` になり
  （2/2再現）、configVersion が進みませんでした。
  待ちを明示的に分類します：job 系（sync-device
  apply、トークンローテーション、変更系、未知の
  raw メッセージ）は原典 `jobTimeout`（180秒、環境
  変数 `JOB_TIMEOUT`）、直接読み取り系（統計、
  info、経路、ログ、BGP/LTE/WiFi 状態）は原典
  `directMessageTimeout`（15秒、環境変数
  `DIRECT_MESSAGE_TIMEOUT`。パケットトレースは
  捕捉窓＋余裕を許容し job 予算で頭打ち）、
  証明書生成は従来の120秒、キューへフォール
  バックする配送試行は有界な30秒のままです。
  両キーは既存の configs.js 互換設定（JSON
  オーバーレイ／環境変数、1秒未満は1秒へ
  クランプ）に従います。frontend/api-client は
  fetch タイムアウトを設定していないため先に
  切れることはありません。前段のリバース
  プロキシが長い apply を先に切る可能性は原典
  構成でも同じ前提で残ります。分類・設定の
  単体テストで検証済み。実機再検証（再起動直後
  初回 apply）は第22弾待ちです。

- **参照中の path label（および peer、link monitor、
  インストール済みポリシー、application
  identification、トンネル使用中デバイス）の削除が
  拒否されるようになりました**（backend、パッチ169、
  未決事項 ED-02。発見事項 F54）：汎用 delete は
  任意の文書を削除していたため、インタフェース・
  トンネル・ML ポリシーがまだ名指ししている path
  label を消すと参照が宙に浮き、保存設定を手で直す
  まで以降の apply が全て
  `pathlabel <id> not found` で失敗しました。削除は
  使用中は 400 で拒否され、path label は原典の文言
  （`Path label is used by N devices, N tunnels, N
  policies`、ゼロ項は省略。インタフェースは id／
  name 両照合、ML ルールの link は name／id 両照合
  で、旧 `labels` キー・flat 形・`{label}` 形も
  含む）を使い、path label の `type` 変更も同様に
  拒否されます。同型監査として、active トンネルが
  名指しする peer、インタフェースが名指しする link
  monitor、デバイスのポリシースロットに
  インストール済み（`install*`）の ML／firewall／
  QoS ポリシー（QoS はインタフェース `qosPolicy`
  経由も）、ポリシーの `trafficId`／`appId` が
  名指しする application identification、active
  トンネルが名指しするデバイス（単体・bulk 削除。
  bulk は先に全件検証し、拒否時は1件も消さない）
  もガードします。件数は組織スコープです。原典が
  拒否時に 500 を返す箇所では、reflexion は意図的に
  一律 400 を返します。削除成功は従来どおり 200
  です。運用上の影響：撤去順序が重要になります。
  先に参照を外し（割当解除、トンネルの無効化・
  削除、ポリシーのアンインストール）、その後に
  削除してください。デバイスやトンネルより先に
  label やポリシーを消す teardown は途中で拒否
  されます。検証は使用件数カウンタの unit テスト
  （参照形状全種）と contract テスト（名前付き
  拒否、存続確認、type 変更拒否、bulk の事前検証、
  参照除去後の削除成功）までで、実機再検証は
  待ちです。
- **VPP 再起動直後の初回 apply が、インタフェースの
  生成を待つようになりました**（agent、パッチ168、
  未決事項 ED-02。発見事項 F53）：VPP の binary-API
  ソケットは、startup-config exec が AF-XDP
  インタフェースを生成するより先に応答します
  （ピン留め VPP で約7秒の窓を実測）。そのため VPP
  再起動と競合した初回 apply／restore は、まだ存在
  しないインタフェースへ投入し、`set interface ...`
  行は unknown-interface として無言で no-op し、
  `lcp create` は unknown input で hard-fail して
  502 になっていました。agent は VPP プレーンの
  全 apply の先頭、F18 リンクアップ再主張の後・
  F23 付着チェックの前に、インタフェース準備
  pre-flight を実行します：結果プランが名指す
  カーネル所有でなく解決済み VPP 名で名指された
  物理インタフェース全件（placeholder 名は除外）が
  ライブの `sw_interface_dump` に現れるまで、
  30秒予算・500ms 間隔でポーリングします（F44 の
  有界待ち形式。各ポーリングは F51 の透過再接続に
  乗り、dump エラーは致命ではなく未準備として
  扱います）。待機は1回だけログし、予算を使い切る
  と、何も適用せず、欠けたインタフェース・予算・
  最後の dump エラーを挙げて名前付きで失敗します。
  カーネル／cradle プラン、トンネルのみのプラン、
  カーネル所有デバイスは決して待ちません。検証は
  scripted-dump の agent テスト（競合収束、dump
  エラー後の準備完了、未出現時の名前付き失敗と
  無適用、待たない形状、F23 との順序）。実機
  再検証は待ちです。
- **multilink リンク DPO が、リンク追加後に next hop が
  解決してもブラックホールしなくなりました**（fwabf
  プラグイン、パッチ167、未決事項 ED-02。発見事項 F52、
  第20弾で観測）：リンク毎の転送 DPO はリンク追加時に
  1回だけ `fib_path_list_contribute_forwarding` した
  スナップショットで、FIB child 登録が無かったため、
  load-balance bucket の next-node がその時点の解決状態で
  凍結していました——ゲートウェイ隣接未解決なら
  `ip4-arp`、インタフェースにアドレス／up より先に
  リンクを投入すれば drop。隣接解決は adjacency を
  その場で完成させるだけで bucket に触れず、agent は
  不変のリンクを再追加しないため、操舵されたパケットは
  永久にブラックホールしました（`ip4-arp` の
  "ARP requests resolved" がパケット毎に +1、ラベル
  hits は動き、show 系は全て健全）。治るのはリンク
  del＋再追加のみでした。プラグインは
  `reflexion-fwabf-link` FIB ノード型を登録し、各リンクを
  その path list の child として登録
  （`fib_path_list_child_add`／`child_remove`）、
  back-walk コールバックが転送を再寄与
  （`dpo_copy`＋`dpo_stack_from_node`）して shim 表の
  （fwd, dpo_index, next_node）を差し替え、旧 DPO を
  unlock します。Rust 側は (dpo_index, next_node) の組を
  一切キャッシュせず、データパスがフレーム中保持する
  プラグイン状態ロックの下で、パケット毎に shim getter
  経由で現在の組を読みます。検証はピン留め VPP
  27.02-rc0~975 へのパケット注入（pg インタフェース）：
  隣接未解決で追加したリンクが解決後に再追加なしで
  対向 MAC 付き egress、アドレス／up 前に追加した
  リンクが後から egress、解決済み priority／swap が
  選択 WAN へ egress、リンク del／再追加サイクルも
  クリーン（7/7）。`shim.c` はピン留め 26.06 ヘッダでも
  コンパイルでき、FIB／DPO シンボルは全て同ツリーの
  libvnet で解決します（`fib_node_register_new_type` は
  両ピン版で export 済み）。ツリー内プラグインビルドは
  プラグイン README 記録の既存理由（vendored crate）で
  27.02 専用のままで、26.06 プラグインロードは主張
  しません。実機再検証は第21弾待ち。残件として記録し
  未実装：キャリアダウン切替は別途の設計判断で、
  AF-XDP キャリアは VPP ハードウェアリンク状態へ伝播
  せず、priority 順序はリンク品質を無視します——
  キャリアが落ちたリンクは本修正ではまだ切り替わり
  ません。合格主張なし、親21件不変。
- **VPP 再起動後の初回 apply が古い API ソケットで失敗
  しなくなりました**（agent、パッチ165、未決事項
  ED-02。発見事項 F51、第19弾で観測）：binary-API
  クライアントがソケットを再起動跨ぎで保持していた
  ため、F23 復旧手順（VPP 再起動→apply）の1回目が
  `nat44_ed_plugin_enable_disable: Broken pipe`
  （HTTP 502）で失敗し、新規接続になる2回目でようやく
  成功していました。接続系エラー（broken pipe、
  connection reset/aborted/refused、not connected、
  EOF）で失敗した call／dump／プラグイン存在プローブは、
  接続を破棄して新規ハンドシェイク／メッセージ表で
  1回だけ再接続し、1回だけ再送します。存在プローブは
  保持した表を `control_ping` 往復で検証するため、
  再起動と共に配備されたプラグインが不在と読まれる
  こともありません。retval・プロトコル・タイムアウト
  エラーは再試行せず、再試行も失敗すれば両方の原因を
  伴って名前付きで表面化します。再送の安全性は収束
  設計によります（計画全体の再 apply、F17 の
  望ましい状態到達済み分類、置換型 setter）。再起動の
  場合は新インスタンスが1回目を受け取っていません。
  残る例外は、再起動なしの接続断が create 型 call の
  投入後に起きた場合で、未付着の ACL／classify
  オブジェクトが1個 VPP 内に孤児化し得ることを
  トランスポート文書に記録しました。同型監査：この
  クライアントが agent 唯一の保持型デーモンソケットで
  （実ターゲット、fwabf トランスポート、品質モニタ、
  watchdog）、FRR `vtysh`、zebra-rs／cradle `vtyctl`、
  strongSwan `swanctl`、NetworkManager `nmcli`、
  `vppctl` CLI トランスポート、ホスト設定はいずれも
  呼び出し毎のサブプロセス、backend チャネルは既に
  バックオフ付き再接続を行います。検証は fake socksvr
  テストまで（陳腐化ソケットでの call／dump／プローブ
  回復、再試行ちょうど1回、2回目失敗の名前付き表面化、
  非接続エラーの非再試行）。実機再検証待ち：稼働中
  agent の下で VPP を再起動し、初回 apply 成功を確認。
  合格主張なし、親21件不変。
- **AF_XDP apply が死んだデータプレーンに対して成功を
  報告しなくなりました**（agent、パッチ160、未決事項
  ED-02。発見事項 F23、本人決定2026-12-21：検知のみ、
  自己回復なし）：AF-XDP プレーンの毎 apply 冒頭で、
  列挙ホスト netdev の現在インスタンスが XDP プログラムを
  持つこと（`ip -details link show dev <name>`）を確認
  します。稼働中 VPP 下で再作成された netdev（AF_XDP
  ソケットが削除済みインスタンスに束縛されたままの
  第4弾形）は、陳腐化 netdev 全件を集約して名前付きで
  apply を失敗させ、何も適用しません。agent は
  インタフェース再作成も VPP 再起動もせず、回復は
  運用者／Ansible に残ります。プログラム無し出力形は
  ローカル実測（netns 内 veth、iproute2 6.1.0）で、
  実機確認と実付着形／プログラム名の捕捉は第19弾作業の
  ため、証明するのは固定したプログラム同一性ではなく
  存在です。DPDK・af-packet の同型は登録簿に記録のみで
  修正していません。
- **VPP 再起動後の空 fwabf プラグインに対して multilink
  収束が成功を報告しなくなりました**（agent、パッチ159、
  未決事項 ML-01／ED-02b。F19 監査項目 (a)、重大度高、
  2026-12-21 本人決定の選択肢 (i)）：差分の前に、収束は
  記録リンク／ポリシーをプラグインのポリシー／ラベル dump
  （両ファミリ）と照合します。欠落や不一致があれば名前付きで
  ログし、dump に現存するものを解体し、記録状態を無効化して
  （ラベル ID は安定保持、ポリシー ID カウンタは巻き戻さず、
  記録 ACL は意図的に削除しない）、望ましい状態を全体再投入
  します。一致する dump では適用は冪等な no-op のままで、
  multilink の無いデバイスは引き続きプラグインに一切触れ
  ません。同種監査では品質モニタのヒステリシスのみの送信も
  修正しました。値は probe 60 tick 毎に無条件で再送される
  ため、プラグイン側の品質リセットでリンクが完全品質と
  読まれ続けることはありません。cradle 操舵ループと
  アプリケーション install スキップの同種事例は重大度付きで
  設計メモ（`docs/edge/phase5/phase5-multilink-dump-reconcile.ja.md`）
  に記録しました。検証はプラグイン dump 意味論を持つ fake
  transport テストまで（空プラグイン模擬、部分喪失、未記録
  オブジェクト、一致 dump の冪等性、再起動後の撤回）。実機
  再検証は P6-08b/c multilink 交通脚と共に第19弾待ちで、
  合格主張は無く、件数は親21件で不変です。

- **WAN アドレス宛の TTL 1 制御トラフィックが VPP
  プレーンでローカル配送されるようになりました**
  （plugin + agent、パッチ154、Phase 6 第17弾発見
  F48）：第17弾は AF-XDP で BGP OpenSent と OSPF
  Exchange まで進みましたが（F46 の両半分は動作）、
  対向の BGP OPEN が届きませんでした。bgpd は接続
  済みソケットに IP_TTL 1 を設定し、ハンドシェイクは
  既定 TTL で通っていたのに対し、NAT44 out2in は
  セッション・静的マッピング・identity mapping の
  どの裁定よりも前にトランジット TTL チェックを
  適用するため、WAN アドレス宛の TTL 1 パケットは
  すべて（TCP/UDP/ICMP、SYN 含む。ピン留め VPP
  プローブのマトリクスで確認）ICMP time-exceeded で
  死んでいました。実機のカウンタ算術（OPEN 再送2回で
  hop-limit/blackholed が +2）とも一致します。
  `reflexion-local-control` ノードはローカル宛 TTL 1
  パケットも `ip4-lookup` へ振り分けるようになり、
  別カウンタで数えます。TTL 2 以上は NAT44 裁定の
  ままです。セッション戻りと静的フォワードも TTL 1
  では従来配送されていなかったことをプローブで
  確認済みのため、裁定結果を奪うことはありません
  （そのようなパケットは time-exceeded の代わりに
  ローカルスタックへ punt されます）。同じプローブで
  F46 ノードがバッファの `ip.fib_index`
  （save_protocol 共用体）を FIB インデックスとして
  読んでいたことも判明しました。値が既定 FIB の
  間だけ無害で、TTL 1 TCP がノードに届くと
  クラッシュするため、`vlib_buffer_get_ip4_fib_index`
  に修正しました。実機再検証は第18弾（P6-11b BGP
  Established）待ちで、合格主張はなく、未決は親21件
  のままです。
- **保存インタフェース MTU が VPP インタフェースと
  その linux-cp tap に届くようになりました**
  （agent、パッチ153、Phase 6 第17弾発見 F47）：
  `mtu` フィールドは backend から add-interface
  リクエストへ渡っていましたが誰も消費しておらず、
  VPP インタフェースと tap は保存値 1500 に対して
  VPP 既定の 9000 のままで、手動で直した tap MTU も
  次回 apply の linux-cp 同期で 9000 に戻り、MTU 9000
  を広告する OSPF Database Description を 1500 の
  対向が拒否して隣接が Exchange/ExStart で止まって
  いました（手動で tap を 1500 にすると OSPF Full、
  カーネルと VPP FIB の両方に経路が入り ping も
  通ることを実機で機構証明済み）。変換器は MTU
  （既定 1500、存在するが不正な値は名指しで失敗）を
  `lcp create` の前に VPP インタフェースへ、
  カーネル系プレーンではカーネルデバイスへ、さらに
  同じ監査で見つけた Edge Loopback、カーネル所有
  （LTE/WiFi の素の形式）、明示 MTU のローカル tap
  へ描画します。CLI セクションの後は agent が tap
  側を明示的に設定して両側を読み戻し、不一致なら
  ルーティング開始前に apply を名指しで失敗させ、
  プランを離れるインタフェースは 1500 既定へ
  戻します。同じパッチで第17弾の観測2件も閉じます：
  再配布 route-map の access-list は空のとき明示的な
  `deny any` 本体を持ち（P6-11d。存在しないリストに
  対する bgpd の NO_MATCH 警告が出なくなり、LAN NAT
  の permit 項目が影に隠れることはありません）、
  空のパケットトレースは
  `["No packets in trace buffer"]` ではなく空リストを
  返します（P6-16a）。実機再検証は第18弾待ちで、
  合格主張はなく、未決は親21件のままです。
- **WAN アドレス宛の制御プレーンユニキャストが VPP
  プレーンでローカル配送されるようになりました**
  （agent + plugin、パッチ151、Phase 6 第16弾発見
  F46）：NAT44 の out2in feature は `ip4-lookup`
  より前に走るため、WAN インタフェース自身の
  アドレス（NAT プールアドレス）宛のパケットが
  ローカル配送ではなく変換候補として扱われて
  いました。BGP SYN-ACK と IKE/BFD の UDP は
  `nat44-ed-out2in-slowpath no translation` で落ち、
  OSPF の Database Description（proto 89、TTL 1）は
  トランジットとして転送され ICMP time-exceeded が
  返るため、AF-XDP プレーンでは BGP が Connect、
  OSPF が ExStart で止まり、マルチキャスト hello と
  NAT セッションの ICMP だけが通っていました。
  NAT WAN には自アドレスの address-only NAT44
  identity mapping（NAT44 がセッション、静的
  マッピング、identity の順に裁定するため、LAN
  セッションの戻りとポートフォワードは変換され、
  LAN 宛の内向き開始は落ち続けます）と、
  `nat-pre-out2in` より前に置かれたプラグインの
  新ノード `reflexion-local-control`（NAT44 が
  変換できないプロトコル＝OSPF/GRE/ESP の
  ローカル宛パケットを FIB receive 項目で
  `ip4-lookup` へ直接振り分け。DHCP で学習した
  WAN アドレスも対象で、描画時に静的アドレスが
  要る identity 側は DHCP WAN では名指し注記に
  なります）が付くようになりました。IKE が
  影響を受けなかったのは、トンネルが VXLAN
  underlay 上にあり、そのポートに既に identity
  mapping があったためです（F24）。NAT WAN を
  含むプランは更新済みプラグインを要し、無ければ
  preflight で名指し失敗します。ピン留め VPP
  プローブ（27.02、再構築プラグインとの複合。
  smoke は両ピン）：制御セットのローカル
  demux/punt 配送、セッション・静的マッピングの
  優先順位維持、LAN 内向き開始の遮断継続、撤回で
  基準の drop 復帰、再適用クリーン。linux-cp tap
  から FRR への跳躍はローカル未プローブ
  （プラグインがサンドボックスでロードできない
  ため）で、実機再検証は第17弾（P6-11b）待ち、
  このパッチで ED-02d/ED-14 の脚が合格することは
  ありません。

- **物理インタフェースの OSPF 指定と BGP
  send-community が描画されるようになりました**
  （backend + agent、パッチ150、Phase 6 第16弾発見
  G1/G2/G3）：インタフェースの OSPF 指定は syncgen
  が `routing` オブジェクト＋`ospf` 素通しに変換
  していましたが、agent の物理インタフェース変換
  がそれを消費せず、FRR に `network` 行が出ない
  ためインタフェース指定だけでは隣接が張れません
  でした（`ospf.custom` の回避策は実機で有効）。
  syncgen は保存形式の全て（文書文字列、名前リスト、
  オブジェクトリスト、`ospf` オブジェクト、`bgp`
  フラグ）を正規化し、agent は物理・カーネル所有・
  loopback インタフェースで、カーネルと VPP/AF-XDP
  の FRR プレーン（`network <addr> area`＋
  インタフェース毎の cost/priority/network-type/
  タイマー、DHCP は `ip ospf area`）と zebra-rs の
  area インタフェース項目として描画します。BGP
  neighbor の `sendCommunity`（保存形は kind 文字列、
  syncgen は JSON bool で出し agent は文字列として
  読んでいた）は無言で
  `no neighbor ... send-community all` になって
  いました。syncgen は kind を出し（`true` は
  `all`）、agent は両形式を受け付け、未知の kind は
  名指しで失敗します。同監査で syncgen/agent 境界の
  同族の無言脱落も修正しました：インタフェース
  `bandwidthMbps` と `dnsServers` が境界を越えて
  いなかった、BGP グローバル `custom` と OSPF
  グローバルタイマーの脱落、neighbor IP の保存
  プレフィックス残留、ゼロのタイマー/multi-hop の
  文字通り描画、両側での bool/string/number 生産者
  形式（文字列 bool、数値文字列、整数値 float）の
  既定値落ち。解析できない routing フィールドは
  名指しで失敗します。G3：LAN NAT 再配布 route-map
  の骨格は BGP 設定時に常時描画され、
  `redistribute static route-map
  flexiwan-redist-lan-nat-rm` の参照が宙に浮く
  ことはありません。描画と境界跨ぎ生成はテスト
  検証済み、実機再検証は第17弾待ちで、このパッチで
  ED-02d/ED-14 の脚が合格することはありません。

- **tunnel-mode ESP の内側 GRE が保護 GRE で
  落ちなくなりました**（agent、パッチ147、Phase 6
  発見 F45）：tunnel-mode 対向（strongSwan、カーネル
  プレーンの xfrm）では ESP の内側パケットは GRE
  パケットそのもので、VPP の復号はそれを保護
  `gre<N>` で受信したものとして配送します。その
  インタフェースは IP4 無効のブリッジメンバーの
  ため、パケットは GRE ハンドラに届く前に
  `ip4-not-enabled` で落ちていました（第14弾では
  `ip4-local` 未知プロトコルとして計数され、復号数
  と drop 数が一致）。VPP 対向は transport-mode
  配送を交渉するため、VPP 対 VPP 鏡像プローブは
  通過していました。agent は PSK 静的 SA と IKEv2
  の両トンネル構築で
  `set interface unnumbered gre<N> use loop<M>`
  （transport loopback のアドレス借用）を描画し、
  保護 GRE で IP4 を有効化します。撤回行は不要です
  （GRE 削除が包含することをプローブ確認済み）。
  ローカルのピン留め VPP プローブ（27.02）：
  VXLAN 内 tunnel-mode ESP の内側 GRE が LAN へ
  配送され、送信暗号化も動作し、transport
  loopback の ARP／IKE に影響なく、VPP 対 VPP
  鏡像も引き続き通過。CLI 形式・再適用の冪等性・
  削除包含は両ピン（26.06／27.02）で確認済み。
  実機再検証は第15弾で、それまで P6-13e は不合格
  のまま、合格は記録しません。
- **apply が FRR の watchdog 再起動を乗り越え、
  半端な投入で終わらなくなりました**（agent、
  パッチ145、Phase 6 第13弾発見 F44）：第13弾の
  IKEv2 トンネル apply が、watchdog で殺された
  FRR を systemd が再起動している窓に当たり
  （ディストロ unit の1分 watchdog。本配備は
  watchdog 値を設定していません）、vtysh が
  `failed to connect to any daemons` を返して
  apply が502になりました。VPP トンネルは投入済み、
  DIA 経路は残ったままという半端な状態でした。
  再起動後は linux-cp 経路も、成功した apply を
  1回挟んでも VPP FIB に戻らず、2回目でようやく
  戻りました。agent は何も変更する前に FRR が
  応答することを確認し（apply と同じ vtysh 接続
  経路での zebra 読み取り）、その「到達不能」
  結果だけを、事前確認・撤回・apply・write の
  各呼び出しで、watchdog 期間＋再起動を覆う
  有限予算内で再試行します。予算を使い切れば
  何も投入せず名指しで失敗します。FRR apply の
  後は VPP FIB を読み戻し、plan の静的経路が
  すべて解決済みエントリとして有限待ち内に
  現れなければ名指しで失敗し、次の sync が
  FRR 設定全体を再投入します。13e のトンネル
  トラフィック不達は別発見 F45 として記録します
  （SA 成立、ESP カウンタ増加、復号パケットが
  gre0 で drop）。agent のトンネル形状・NAT44／
  VXLAN 形式・AF-XDP offset 配置はいずれも
  ローカルのピン留め VPP 鏡像プローブを通過した
  ため、推測による修正は含めず、第14弾に診断
  キャプチャ一覧を持ち越します。実機再検証は
  第14弾で、P6-13e は FAIL のまま、合格記録は
  ありません。
- **AF-XDP QoS 有効化で NAT44 のセッション生成が
  黒穴化しなくなりました**（reflexion-lannat
  プラグイン、パッチ144、Phase 6 第13弾発見
  F43）：第13弾では DSCP マークルール投入と
  marked カウンタ増加は確認できたものの、QoS
  有効化で全トラフィックが止まりました（SYN
  再送のみ、ping 100% loss、NAT44 の
  `non-SYN packet try to create session`／
  `unsupported ICMP type` 増加）。機構はピン留め
  27.02 プローブで確定：`ip4-sv-reassembly-feature`
  が NAT44 向けに L4 ポート・プロトコル・TCP
  フラグ／ICMP type をバッファ opaque
  （`ip.reass`）へキャッシュし、上流制約で
  `ip4-policer-classify` の前に走ります。その
  policer-classify が classify エントリの
  `opaque_index`（プログラム値 ~0）と hash を
  キャッシュ末尾へ上書きするため、キャッシュ
  されたプロトコルとフラグ／type が 0xff として
  読まれ、NAT44 slowpath が新規セッションを
  全て拒否していました。mark ノード追加前は
  arc が偶然 policer-classify を `nat-pre-in2out`
  の後に並べていたものが、ノード登録でその
  無制約な順序が反転しました。mark ノードを
  `nat-pre-in2out`／`nat-pre-out2in` の前に
  固定し、NAT44 が読む前に上書きされた
  キャッシュ欄を current data のパケットから
  再計算します。AF-XDP 配置（パケットが
  `b->data` の256バイト先、classify chain＋
  policer＋mark＋NAT44 複合）プローブ：SYN と
  ICMP echo が双方向とも NAT44 を通過し、
  EF/AF11 マーキングが ECN 保持・チェックサム
  正常でワイヤに出て、通常配置も同様、撤回／
  再適用もクリーン。プラグインは両ピン留め
  ツリー（26.06、27.02。キャッシュのビット配置
  が異なるため Makefile がツリーのヘッダを
  探ります）でビルド・ロード・スモーク合格。
  mark ノード無しで classify のみ attach した
  場合は上流の opaque 競合が残ります——agent は
  常に両者を対で投入します。実機再検証は
  第14弾で、P6-07b は FAIL のまま、合格は
  記録しません。
- **AF-XDP QoS の DSCP マーキングがバッファ先頭でなく
  パケットへ書くようになりました**（agent＋
  reflexion-lannat プラグイン、パッチ141、Phase 6
  第12弾発見 F41）：第12弾でパッチ139の256バイト
  オフセット導出が実機確認されました（hits は
  skip-17 表のみ、inbound policing 区別あり、mark
  policer の conform カウンタ増加）。しかし DSCP は
  ワイヤに出ませんでした（両フローとも tos 0x0、
  中盤パケット含む）。policer-classify の
  mark-and-transmit 書き込みは `current_data` を
  無視して `b->data + 15` 起点です——ピン留め27.02
  逆アセンブル（ethertype 照合は `b->data + 12`、
  TOS 書き込みは `b->data + 15`、ECN 保持、
  チェックサムもそこで再計算）とプローブ
  （`b->data + 256` に模擬配置したパケットでは
  headroom の TOS バイトが EF になり、分類された
  パケットの TOS は 0 のまま）で確認——ため、
  AF-XDP ではマークが UMEM headroom に落ちます。
  分類と policing は policer-classify に残し、
  アクションは transmit/drop のみにしました
  （mark アクションの利用者はアプリケーション識別
  の marker/threshold policer のみで、QoS 族の
  policer は元々マークしません）。既存の
  reflexion-lannat プラグインに新しい
  `reflexion-dscp-mark` ノードを追加し、
  ip4-unicast arc で `ip4-policer-classify` の後、
  `reflexion-lannat` の前に置いて、同じ
  アプリケーションルールをパケットの current data
  で再照合し、そこへ DSCP を書きます（ECN 保持、
  チェックサム再計算）。threshold policer が落とした
  パケットはマークされず、生き残ったパケットは
  入力ドライバの配置によらずマークされます。
  agent はプラグイン dump からインタフェース毎の
  ルールリストを収束し、読み戻しで検証し、陳腐化
  インタフェースを消去します。プラグイン事前検査は
  アプリケーション識別 plan に mark ノードを要求し、
  旧プラグインは適用前に名指しで失敗します。
  ピン留め27.02で、current_data を進めるプローブ
  ノードにより AF-XDP 配置を模擬して検証：
  オフセット／通常両配置・双方向とも EF で出て
  （tos 0xb8、ECN 設定時は 0xbb、チェックサム
  正常）、threshold policing は超過分を落とし
  （プローブレートで100件中16件 conform）、
  ルール撤回で tos 0x0/0x3 に戻ります。プラグインは
  両ピン留めツリー（26.06と27.02）でビルドできます。
  実機再検証は第13弾で、P6-07b はそれまで FAIL の
  まま、子項目合格は記録しません。VLAN タグ付き
  形式は両 classify ウィンドウとも外れるままです
  （F34 の制限、不変——mark ノード自体は配置・
  タグに依存しませんが、分類と policing は
  依存します）。

- **VPP ESP に同期 crypto engine が入り、IKEv2
  profile 残留が収束で消えるようになりました**
  （Edge Ansible＋agent、パッチ142、Phase 6
  第12弾発見 F42）：P6-13e は交渉して CHILD SA を
  インストールした後、全 ESP パケットを
  "crypto engine error" で落としていました。
  ピン留めパッケージ集合に `vpp-crypto-engines`
  が無く、async な `sw_scheduler` engine だけが
  登録され、IPSec async mode は off でした。同
  パッケージ（openssl/native/ipsecmb engine、
  他と同じくピン留め・hold）を全 VPP プレーンに
  導入し、変更時は VPP を再起動し、収束宣言の
  前に同期 engine の登録を検証します。ピン留め
  VPP プローブ：パッケージがあれば engine は
  既定で登録され、startup.conf の stanza も
  worker スレッドも無く async mode off でも
  暗号化できます（GRE tunnel-protect 経由の
  packet-generator ESP：パッケージ無しでは
  crypto-engine-error で 4/4 drop、有りでは
  main core のみで綺麗に暗号化）。worker の
  サイジングは性能上の選択のままです。agent は
  さらに、同期 engine が登録されていない場合に
  ESP を運ぶ plan（IKEv2／静的 SA）を何も
  プログラムする前に名指しで拒否します。第12弾
  の profile 残留（トンネル削除 apply の後も
  `tunnel_1` とその SA が残った件）は毎 apply で
  収束します：結果 plan が名指ししなくなった
  agent 所有の `tunnel_<id>` profile を
  `ikev2_profile_dump` 読み戻し（名前のみ、行内の
  auth データは決して読まない）から削除し、
  一覧の再読みで削除を検証します。ピン留め VPP
  は SA が上がった状態でも profile を削除できる
  （retval 0、プローブ実測）ため、効かない削除は
  apply を名指しで失敗させます。コード修正済み、
  実機再検証は第13弾待ちで、P6-13e はそれまで
  FAIL のまま、子項目合格は記録しません。
- **AF-XDP QoS 分類ウィンドウがドライバの
  パケットオフセットをカバーするようになりました**
  （agent、パッチ139、Phase 6 第11弾発見 F36
  機構2）：P6-07b は binding 読み戻しが正しく
  `ip4-policer-classify` もパケットを処理して
  いるのに hits 0 で再び不合格となり、パッチ135
  で修正した陳腐化 binding 機構は否定されました。
  ノードはパケットの current-data オフセットを
  無視して `b->data` 起点でハッシュし（ピン留め
  27.02 の policer-classify ノードと
  `vnet_classify_hash_packet` の逆アセンブル）、
  AF-XDP は Ethernet ヘッダを `b->data` の256
  バイト先に置きます。プラグインは UMEM を
  `frame_headroom` 256（`sizeof(vlib_buffer_t)`、
  逆アセンブル実測）で登録し、カーネルがその上に
  `XDP_PACKET_HEADROOM`（256）を加えるため、
  パケットは buffer+512 に、`b->data` は
  buffer+256 に来ます（入力ノードは
  `current_data` 256 を記録し、`b->data` 起点の
  classify ウィンドウだけが外します）。全ての
  classify テーブルが両ウィンドウ——
  `skip_n_vectors` 1（パケットが `b->data`：
  packet-generator、af-packet）と17（AF-XDP
  オフセット）——に存在し、同一セッションが同じ
  policer を指してチェーンされるため、どの
  ウィンドウが要るかをプレーンやインタフェース
  種別で決める必要はなく、DPDK と ED-18a
  ハイブリッドの各プレーンは従来の第1ウィンドウを
  保ちます。VLAN タグ付き形式（+4バイト、F34）は
  両ウィンドウとも外れたままで、記録済みの制限
  です。ピン留め VPP でオフセットを模擬した
  パケットによりプローブ検証済みです（skip-1
  のみはミス、skip-17 はヒット、二重チェーンは
  両配置とも双方向ヒットし EF マーキング）。
  256バイトという値はピン留め定数からの導出
  なので、実機再検証は第12弾で、実 AF-XDP 経路
  でのオフセット確認が必要です。P6-07b はそれまで
  FAIL のままで、子項目合格は記録しません。
- **VPP IKEv2 proposal がキーサイズ明示のピン留め
  構文で描画され、部分作成 profile がトンネルより
  長生きせず、PSK がエラーやキャプチャに出なく
  なりました**（agent、パッチ138、Phase 6
  第11弾発見 F39）：P6-13e は profile 作成後に
  `ike-proposal crypto aes-cbc dh modp-2048` で
  apply 失敗し、profile はトンネル撤回の後も
  残留しました。VPP IKEv2 面全体をピン留め VPP
  27.02 に対して監査しました（CLI help と
  バイナリ API プローブ：設定ごとの
  作成／設定／再設定／削除／再削除）。proposal は
  ピン留め CLI 形式（`ike-crypto-alg aes-cbc 256
  ike-integ-alg hmac-sha2-256-128 ike-dh
  modp-2048`、ESP も同様）で描画され、キーサイズは
  spec フィールド、暗号名（`aes256`、
  `aes-cbc-256`）、表の既定値の順に導出します——
  旧描画は落としていたため、モデル上の AES-256 が
  AES-128 を提案していました。モデル上の識別
  タイプも値からの推論ではなく運ぶようになり
  ました。IKE transforms の PRF はピン留め CLI の
  定数 `hmac-sha2-256` になりました（dump 読み戻し
  実測）。従来は integrity ID を複写しており、
  `hmac-sha2-256-128` では PRF transform ですら
  ありませんでした。proposal 検証は CLI の
  暗号／integrity 規律を描画時と事前検査で
  鏡写しし（バイナリ API は任意の transform ID を
  受理します）、セクション失敗時はその実行で
  作った profile を削除し、撤回は add 行が無くても
  撤回対象 IKEv2 行が名指しする profile を削除
  します。秘密値は plan 行／コマンドのエラー、
  op の debug 出力、診断プローブキャプチャで
  伏せ字化します（ピン留めビルドの
  `show ikev2 profile` は PSK を平文表示します）。
  実機再検証は第12弾で、ED-02a.2 は部分合格の
  まま、子項目合格は記録しません。
- **strongSwan opt-in が Ubuntu 26.04 で導入できる
  ようになりました**（Edge Ansible、パッチ137、
  Phase 6 第11弾発見 F38）：`edge_strongswan` の
  既定パッケージ集合は `charon-systemd` と並んで
  `strongswan-charon` を含んでいましたが、26.04
  では両者が Conflicts するため、初回実走は apt
  解決自体ができませんでした。既定は
  `strongswan-swanctl`＋`charon-systemd` に
  なりました——第11弾でラボ側上書きにより導入・
  起動した集合です。既定そのものの実機再検証は
  第12弾で、交渉合格は主張しません。
- **backend 生成の IKEv2 トンネルが kernel
  プレーンで apply できるようになりました**
  （agent、パッチ137、Phase 6 第11弾発見 F40）：
  syncgen は ike/esp proposal spec に原典 backend
  の `integ-alg` を出します（静的 IPsec SA
  オブジェクト側が `integr-alg` です）が、agent の
  swanctl 描画——と VPP proposal 描画——は
  `integr-alg` しか読まなかったため、P6-13a は
  名指しで apply 失敗しました。両描画とも正規の
  `integ-alg` を読み、保存文書向けに旧綴りも
  受理し続けます。同じ監査でトラフィック
  セレクタのポートも見つかりました：保存 peer
  モデルでは文字列で syncgen がそのまま通します
  が、agent は JSON 数値しか読まず、セレクタを
  無言で全範囲に広げていました。両 TS 描画で
  文字列形式を受理します。backend の境界跨ぎ
  テストが生成済み peer IKEv2 文書を agent の
  変換に通します。実機再検証は第12弾で、
  ED-02a.1 は部分合格のまま、子項目合格は
  記録しません。
- **AF-XDP QoS 分類の attach が読み戻し検証付きで
  陳腐化に強くなりました**（agent、パッチ135、
  Phase 6 第10弾発見 F36）：P6-07b は全テーブルで
  classify hits 0 のまま再び不合格でした。第10弾の
  診断（送信元形式セッションのみ）は誤りで、
  切り捨てられた証拠が宛先形式テーブルを隠して
  いました。両形式とも存在し、望ましい状態そのまま
  でピン留め VPP＋NAT44 では双方向 hits します。
  プローブ実測の機構：既存 binding への
  policer-classify テーブル attach は VPP に無言で
  無視され（retval 0、旧 binding 保持、hits は
  旧テーブルに残る）、detach は旧 head を引数に
  した場合のみ効きます（他は -65）。VPP が残った
  まま agent が再起動すると、apply が成功を返す
  一方で分類は陳腐化テーブルを指したままに
  なっていました。agent は binding を読み戻し
  （`cli_inband` 経由の `show classify policer
  type ip4`。`classify_table_by_interface` は
  別名前空間を報告し、`policer_classify_dump` は
  ピン留めビルドで壊れていることを両方実測）、
  陳腐化 head を detach して attach し、読み戻しで
  検証して、binding が付かなければ名指しで
  apply を失敗させます。変化のない望ましい状態も
  早期リターンの前に binding を検証します。
  AF-XDP 経路が classify ノードの起点である
  バッファ先頭からパケットをずらす可能性は
  除外できておらず、第11弾で binding と
  パケットトレースを捕捉します。P6-07b は
  それまで FAIL のまま、子項目合格は記録しません。
- **QoS の数値フィールドが無言で既定値に置き換わらなくなりました**
  （agent、パッチ135、Phase 6 第10弾発見 F37）：
  backend の `convert_qos` はパーセントと重みを
  JSON float（`20.0`）で出しますが、agent は
  `Value::as_u64` で読んでいたため、設定値が
  すべて既定値に落ちていました。第10弾では
  カーネルの colour ladder がポリシーの 20/50
  ではなく既定の 65/80 で動き（逆向き低重要度
  policer の区別が出ず）、HTB クラスは realtime
  上限ではなくフルレートで描画され、VPP の
  threshold policer も既定パーセントでした。
  QoS の数値読み取りは VPP／カーネル両描画で
  整数に加えて整数値 float を受け付け（小数部は
  四捨五入）ます。検証は syncgen の float 形状を
  描画する agent テストまでで、実機再検証は
  第11弾、子項目合格は記録しません。

- **LAN NAT 広告が自身のマッピング prefix を
  ブラックホールしなくなり、内向き開始が NAT44 を
  通るようになった**（agent、パッチ133、Phase 6
  第9弾発見 F33 の (a)(b)。撤回部分はパッチ130）：
  マッピング prefix の FRR 静的経路は `Null0` を
  指しており、linux-cp がそれを VPP FIB へ drop
  経路として同期して LAN NAT loopback の受信経路を
  上書きしていました（P6-06b：双方向100%ロス）。
  ブラックホールを手動で外しても、内向き開始は
  identity mapping が無いため NAT44 out2in で
  `no translation` として落ちていました。原典
  agent が `Null0` を使えたのは linux-cp が無かった
  ためで、1:1 アクションも NAT44 自身のものだった
  ので out2in はマッピングを知っていました。静的
  経路は専用のホスト dummy デバイスを指すように
  なりました（`ip route <prefix> fw-lannat0`。
  ホストコマンドで FRR セクションより前に作成し、
  その否定の後に撤回）。prefix は既存の
  ACL/route-map 再配布のために FRR RIB に残り、
  linux-cp ペアの無いデバイスは同期の通り道を
  与えないため、受信経路が唯一の FIB 経路のままに
  なります。WAN が out feature を持つ場合は、
  マッピングアドレス毎に address-only の NAT44
  identity mapping（flags 8、全プロトコル／ポート）
  も張ります。/24 より広いマッピング prefix は、
  内向き開始が壊れたままになる代わりに名指しで
  拒否します。検証は抽出済みピン留め VPP 27.02 への
  複合プローブ（lannat プラグイン、rx 経路、NAT44
  in/out とプール、identity mapping、パケット注入）
  まで：内向き UDP/ICMP 開始と外向きの両方が
  マッピング送信元を保って通り、再追加は -81、
  再削除は -6、撤回でルール前の挙動に戻ります。
  アドレスを埋めた by-interface 形式は無効である
  ことを実測したため、符号化は address-only 形式
  です。FRR/linux-cp 側はローカルでプローブでき
  ません（抽出ツリーの linux_cp プラグインは
  libnl 欠落でロード不可）。FRR が dummy デバイス
  静的経路をインストールし linux-cp が FIB に
  入れないことは、P6-06b が到達しなかった F26 arc
  再 attach 確認と併せて第10弾の実機再検証です。
  P6-06b はそれまで FAIL のままで、子項目合格は
  記録しません。
- **AF-XDP QoS 分類がパケットに一致するようになった**
  （agent、パッチ132、Phase 6 第9弾発見 F34）：
  apply は成功し policer/classify 状態も両 arc の
  feature 付きで作られていましたが、classify hits
  が 0 のままで、DSCP マーキングも inbound
  policing も一切効いていませんでした（P6-07b）。
  classify テーブルは `skip_n_vectors = 0` で
  IPv4 ヘッダ先頭を起点とする mask レイアウトで
  作られていましたが、classify ウィンドウの起点は
  パケット先頭です。ピン留め VPP 27.02 へ
  packet-generator で注入して実測したところ、
  agent のテーブルそのままでは双方向とも転送は
  されるが hits 0・DSCP 0 で、IPv4 ヘッダ起点に
  直したオフセットでも一致せず、正規の `l3 ip4`
  形式（1 vector skip＝Ethernet ヘッダと IPv4 の
  先頭2バイト、ウィンドウ内オフセットは
  プロトコル7・送信元アドレス10・宛先アドレス14・
  ポート18/20、session match は skip した vector
  を含む48バイトで、32バイトは -7 で拒否）では
  双方向とも 10/10 hits し EF マーキングが出ました。
  出口の `ip4-qos-mark` はこの構成では policer の
  DSCP を上書きしません（`qos_record` が無く、
  書き換え元の記録ビットが無いため。CS1 へ書き換える
  egress map でも実測確認）。VLAN タグ付き attach
  インタフェースではウィンドウが4バイトずれて
  一致しません。テーブルは scope 毎に共有されるため、
  タグ付きインタフェースは既知の制限として残ります。
  検証はピン留め VPP プローブと、第9弾ルール形状を
  バイト単位で含む agent の符号化／レイアウト
  テストまでで、実機再検証は第10弾。P6-07b は
  それまで FAIL のまま、子項目合格は記録しません。
- **カーネル QoS の DSCP マーキングが IP ヘッダ
  チェックサムを壊さなくなりました**（agent、
  パッチ131、Phase 6 第9弾発見 F35）：tc 分類
  フィルタは DSCP 断言を `pedit ex munge ip
  dsfield set <codepoint> retain 0x3` と描画して
  いましたが、tc-pedit(8) の意味論では `retain`
  は set 値が書く dsfield ビットを名指しするため、
  このアクションは ECN ビットだけを書き換え
  （EF 46 も AF11 10 も `val 00020000 mask
  fffcffff` で設置）、IP ヘッダチェックサムを
  ECN の差分ちょうどだけ古いままにしました
  （第9弾 P6-07c：ワイヤ tos 0xb8 -> 0xba、
  bad cksum 0x4e83 -> 0x4e81、分類された TCP が
  ブラックホールし、未分類 ping は通り、qos-off
  で回復）。断言は tc-pedit(8) の DSCP 形式
  `set <codepoint << 2> retain 0xfc` に
  `pipe action csum ip4h` を連結して描画され、
  編集後にヘッダチェックサムが再計算されます。
  ECN ビットは保持されます。これはキャプチャ／
  オフロードの人工物ではなく製品欠陥です：
  チェックサム誤差は TOS の +2 差分と正確に一致し、
  疑似ヘッダ成分はありません。検証は agent 描画
  テスト（tc 行の golden と、描画された pedit を
  一致する全 dsfield 値でシミュレーションし恒等
  編集と csum 連結を assert）までで、ローカル
  カーネルには netns 再現用の tc モジュールが無い
  ため実機再検証は第10弾、P6-07c はそれまで FAIL
  のまま、子項目合格は記録しません。
- **FRR 撤回が apply を詰まらせなくなりました**
  （agent、パッチ130、Phase 6 第9弾発見 F33 の撤回
  部分のみ）：LAN NAT 広告の撤回は FRR 行を1行ずつ
  個別の vtysh 起動で否定していたため、ブロックの
  子行（route-map 下の `no match ip address
  flexiwan-redist-lan-nat-acl`、`router ospf` 下の
  `no redistribute static route-map
  flexiwan-redist-lan-nat-rm`）が囲むブロック無しで
  検証され unknown command で失敗し、以降の apply が
  手動 vtysh＋agent 再起動まで全て 502 で詰まり
  ました。access-list エントリも route-map がまだ
  それに match している間に実行されていました。
  `frr_config` の差分はエントリを囲むヘッダで鍵付け
  するようになり、変更された子行は apply 側でも
  撤回側でもブロック文脈を伴います（`router bgp`
  下の address-family 孫行含む）。撤回はブロック毎に
  検証付きの単一 vtysh 起動として描画の逆順で実行
  され——参照が被参照より先に離れる形を同族全てで
  （再配布→route-map match→access-list、prefix-list
  はその route-map の後、address-family 無効化は
  neighbor 定義より先、router は interface より先）
  ——結果 plan が落とす route-map ブロックは空の
  permit エントリを残さず全体削除され、撤回時の
  不在応答（観測された unknown-command 検証形状、
  `% Network not in table`、同族の綴り）は名指し
  skip で決して詰まりません。apply 側は明示的失敗の
  ままです。広告方式自体は不変で、Null0 経路が
  linux-cp 経由で FIB drop として同期される件と
  identity mapping 無しの NAT44 out2in が内向き開始を
  落とす件（F33 (a)/(b)）は設計段階向けに開いたまま
  です。検証は第9弾の正確な行を使った文脈忠実な
  vtysh fake に対する agent unit テスト（apply・
  撤回・撤回後 apply・2回目 apply・delta の子行のみ
  撤回・不在時撤回）までで、実機再検証は第10弾、
  子項目合格は記録しません。
- **`pci:` 接頭辞なしの interface-map キーが無言で
  無効でなくなりました**（agent、パッチ129、Phase 6
  第9弾発見 F32）：`REFLEXION_INTERFACE_MAP` のキーは
  そのまま保存されていたため、裸の PCI アドレス
  （`0000:00:08.00=p6-wan-a`、sysfs の綴り）は
  `pci:0000:00:08.00` の照会に決して一致しない
  name-book レコードをシードし、マッピングは
  apply がプレースホルダ名を描画して別の場所で
  失敗するまで何も効きませんでした（第9弾：
  `lcp create pci-0000-00-08-00 ...` unknown input、
  HTTP 502）。以前の弾は既存の `pci:` レコードに
  隠れており、F29 の残留除去で露見しました。
  キーは解析時に照会形式へ正規化されるように
  なりました——裸の PCI には `pci:` 接頭辞、PCI の
  hex は小文字化、1桁の function はゼロ埋め、
  VLAN キーの PCI 末尾（裸／接頭辞付き）と裸の
  USB パスも同様——書かれた形式と正規化後の形式を
  名指しする警告ログ付きで、既存の手書き map は
  そのまま動きます。照会形式を持たないキー
  （PCI／VLAN-over-PCI／USB でないもの）、空白を
  含む名前、正規化後の重複キーは、無効なレコードを
  シードせず起動時に明示的に失敗します。
  プログラムで構築した map のシードも同じ正規化と
  拒否を行い、管理インタフェース宛のマッピングは
  従来どおり拒否されます。検証は agent unit テスト
  （裸キーの解決、文書化形式の不変、同族の綴り、
  明示的拒否、管理インタフェース拒否）までで、
  実機再検証は第10弾、子項目合格は記録しません。
- **プレーン切替の撤回が apply を詰まらせなくなりました**
  （agent、パッチ127、Phase 6 第8弾発見 F29）：
  AF-XDP から kernel への切替で最初の kernel apply
  が詰まりました。Edge Ansible が既に VPP を停止
  していた（ED-09b）のに、置き換えられた AF-XDP
  plan の撤回が VPP API／CLI を呼び続け（接続
  拒否）、手動で再起動した VPP には旧インタ
  フェースが無く（`lcp delete` は unknown input）、
  name-book の VPP 名（`p6-wan-a/1`）がカーネル
  netdev として解決しました。復旧には
  `applied.json`／name-book の手作業が必要でした。
  撤回は全ての切替方向で不在の旧プレーンを許容
  するようになりました：VPP を使わない結果 plan
  は VPP API／CLI 経由で撤回せず（ジャーナルに
  名指し skip。状態は停止したプロセスと共に
  消えています）、zebra-rs plan では停止した FRR へ
  否定行を送らず、FRR plan では zebra-rs ドキュ
  メントを適用しません（永続ファイルはプレーン
  再選択時に再収束します）。VPP plan では、撤回が
  VPP 到達不能に当たれば名指し skip となり、
  適用側は従来どおり明示的に失敗します。
  インタフェース自体が消えたオブジェクト（VPP
  バリアント切替は全インタフェースを改名します）
  は不在として分類され、消えた loopback への
  `via rx-ip4` 削除がピン留め VPP で parse error
  になる LAN-NAT 受信経路も含みます（プローブ
  実測）。kernel プレーンを離れる際は multilink
  操舵の `ip rule` 帯とテーブルを撤回し、name-book
  レコードは新プレーンの証拠（カーネル系はホスト
  インベントリ／明示マップ、VPP はライブ dump）
  で検証され、残留名は解決せず落ちます。実機
  再検証は第9弾（cleanup なしの AF-XDP⇔kernel
  往復）で、子項目合格は記録しません。

- **LAN-NAT 1:1 保存ルールのプレーン間統一**
  （agent＋backend、パッチ126、Phase 6 第8弾発見
  F30）：保存ルール1件で両プレーンを賄えません
  でした。カーネル描画は `source.interface` を
  postrouting の `oifname` に使っていたため、正規
  形式のルールの SNAT は LAN 出口に束縛されて
  決して一致せず（外向きはマスカレードに落ち、
  マッピング prefix への内向き開始は100%ロス）、
  内向きには保存された逆向き destination 対が
  必要で、それは VPP プラグインの戻り match を
  固定してそちらの内向き開始を壊しました。保存
  形式は全プレーンで原典形式に統一しました：
  source `{interface, match, action}`（入口 LAN
  インタフェース、内側 prefix、マッピング
  prefix）＋任意の destination 対（戻り対では
  なく、順方向の追加 DNAT。戻り変換は導出）。
  カーネルと cradle の描画は nftables の SNAT
  （出口束縛なし、一般マスカレードより前）と
  マッピング prefix の prerouting DNAT として
  導出し、destination 対は入口インタフェースでの
  順方向 DNAT と、destination action に固定した
  戻り対としてプラグインに倣って描画します。VPP
  描画とパッチ124の広告は不変です。F30以前の
  カーネル回避策形式で保存されたルール
  （`source.interface` が WAN 出口、逆向き
  destination 対、または SNAT のみの形式）は
  agent が読み取り時に移行し、入口は set 内に
  LAN インタフェースがちょうど1つの場合にそれを
  推定、移行は plan に注記します。既知の LAN
  インタフェース上のルールは常に原典の意味論を
  保ちます。backend の sync 生成は destination
  半分を必須としなくなりました（原典は省略）。
  P6-06b/c の実機再検証は、同一保存ルールを
  両プレーンで使う形で第9弾です。子項目合格は
  記録しません。

- **feature arc への再 attach 重複のクローズ**
  （lannat＋multilink プラグイン、パッチ125、
  Phase 6 発見 F26）：パッチ124で lannat
  プラグインはインタフェース毎の feature 有効化を
  追跡済み（遷移時のみ切替、空 attach で
  detach）でした。本パッチはそのビルドが両方の
  ピン留め VPP ツリー（26.06 と 27.02。26.06 は
  追跡変更後のプローブ未実施でした）でロード
  でき、再 attach の反復・空 attach・detach・
  再 detach を通して arc エントリがちょうど1つに
  保たれることを検証します。agent 側は変更不要
  でした：LAN-NAT 収束はプラグイン自身の dump と
  の差分で決まり自前の状態を持たないため、VPP
  再起動後は追跡が無効状態から始まるプラグイン
  への新規 set＋attach として収束します（unit
  テストで固定）。multilink（fwabf）プラグインは
  インタフェース・ファミリ毎の遷移追跡済みでした
  が、attach／detach／ポリシー削除の状態を
  feature 切替より先に記録していたため、切替
  失敗は再試行で回復できませんでした（再 attach
  は feature 未有効のまま成功を返し、再 detach／
  ポリシー削除は feature 有効のまま「未 attach」
  「ポリシー無し」を返しました）。切替を状態
  記録より先に行うようにし、失敗時は従来状態が
  残って再試行が切替を再実行します。子項目合格
  は記録せず、実機再検証は P6-06b と共に第9弾
  です。

- **LAN-NAT 1:1 マッピング prefix の広告**（agent＋
  lannat プラグイン、パッチ124、Phase 6 第8弾発見
  F27）：マッピング（source action）prefix の経路が
  VPP FIB にも FRR にも無く、plan の注記は
  「applier が静的経路として広告する」と主張して
  いましたが実装が無かったため、戻り／内向き
  トラフィックが届きませんでした（P6-06b）。
  translator は原典 agent の広告を描画するように
  なりました：マッピング prefix 毎に VPP の
  receive 経路（`ip route add <prefix> via rx-ip4
  <lan-nat-loopback>`。原典の INTERFACE_RX 経路の
  CLI 形式で、ピン留め VPP 27.02 でプローブ実測
  済み——パケットは loopback から再入し、戻り
  match が発火し、静的 neighbor も glean 隣接も
  不要で、追加／削除の反復は無言で成功）、
  FRR プレーンでは原典の
  `ip route <prefix> Null0` と
  `flexiwan-redist-lan-nat-acl` access-list への
  prefix 登録、対応する route-map、OSPF の
  その route-map 経由の再配布（BGP は従来から
  その route-map 経由で再配布）です。撤回は FRR
  行を否定し、receive 経路を loopback より先に
  削除します。繰り返し apply は冪等です。
  zebra-rs プレーンでは VPP 経路のみで、対向への
  広告が無いことは plan に注記します。lannat
  プラグインはインタフェース毎の feature 有効化を
  追跡するようになり、再 attach でノードが arc に
  重複せず、空の match list（または detach）では
  feature が match 無しのまま有効に残らず無効に
  なります。P6-06b の実機再検証は第9弾で、
  子項目合格は記録しません。

- **AF-XDP QoS 適用：appid マーカーポリサーの形状**
  （agent、パッチ123、Phase 6 第8弾発見 F28）：
  AF-XDP QoS 適用が決定的に 502 で失敗していました
  ——`policer_add_del: VPP error -7 creating policer
  reflexion-appid-mark-2-2`。マーカーは 1R2C
  ポリサーなのに非ゼロの excess burst
  （`eb = cb = 125,000,000`）を持っていました。
  ピン留め VPP 27.02 へのバイナリ API プローブで、
  レートとバースト自体は受理され（cir
  10,000,000 kbps、cb 125,000,000）、VPP は 1R2C
  ポリサーに `eir = eb = 0` を要求し、非ゼロ値を
  -7 で拒否することが分かりました。マーカーと
  重要度別 threshold ポリサー（同型の欠陥）は
  `eir`／`eb` をゼロのままにし、レート・
  バースト・mark-and-transmit／drop アクションは
  不変です。全4ポリサーコンストラクタの監査：
  インタフェースポリサーは既に正しい形状で、ゼロの
  RX 帯域を cir 1 にクランプします（cir 0 も -7）。
  2R3C 分類ポリサーはゼロまたは逆転した保存
  パーセントを受理形状（全レート非ゼロ、
  `eir >= cir`）へクランプします。P6-07b の実機
  再検証は第9弾で、子項目合格は記録しません。

- **カーネル QoS 初回適用：tc teardown が既定 noqueue
  root を許容**（agent、パッチ122、Phase 6 第8弾発見
  F31）：既定の noqueue qdisc のみを持つカーネル
  プレーンのインタフェースへの初回 QoS 適用が 502 で
  失敗していました。teardown の
  `tc qdisc del dev <wan> root` が `Cannot delete
  qdisc with handle of zero` を返し、F14 の意図ゲート
  付き冪等性分類がこの不在形状を知らなかったためです。
  分類器はこれを削除意図の成功として扱います（追加
  意図では従来どおり失敗）。tc teardown 表面全体の
  監査：agent が削除するのは root と ingress の qdisc
  のみ（ingress 不在は `Cannot find specified qdisc`
  で分類済み）、tc class/filter の削除はどこにも無く
  （ツリーは root と共に消えます）、Ansible・ラボ
  スクリプト・applications のシェル teardown は既に
  `|| true` 付きです。P6-07c の実機再検証は第9弾で、
  子項目合格は記録しません。

- **トンネル TCP MSS クランプと loopback MTU 形式**
  （agent＋backend、パッチ120、Phase 6 第6弾の
  発見事項 F25）：VPP プレーンの VXLAN トンネルを
  通る順方向デフォルト MSS TCP がブラックホール
  していた（P6-05b PARTIAL）。agent は backend が
  計算する `tcp-mss-clamp` を描画せず（「plan の
  外で適用」と注記していた）、loopback MTU 行は
  物理形式 `set interface mtu <n> loop<N>` で、
  ピン留め VPP が Unsupported として拒否していた
  （終了コード0で無言）。ルーティング loopback は
  MTU 9000 のまま、クランプも PTB も無かった。
  agent は原典 agent のクランプ形式をルーティング
  loopback へ描画し（`set interface tcp-mss-clamp
  loop<N> ip4 tx ip4-mss <m> ip6 tx ip6-mss <m>`、
  全暗号モード）、MTU はプロトコル形式
  （`set interface mtu packet <n> loop<N>`、ピン
  留め VPP 27.02 でプローブ実測。クランプの
  設定／反復／無効化と `show interface
  tcp-mss-clamp` も同様）になった。backend は
  クランプ導出時に非暗号トンネルへ実際の VXLAN
  オーバーヘッド50バイトを計上する（原典は0）。
  MTU 1500 の WAN ではクランプは1460でなく1410に
  なり、ジャンボ WAN は不変（1500上限が先に効く）。
  カーネル系プレーンはクランプ規則を描画しない
  （トンネルデバイス MTU とカーネル PMTU が
  セグメントを制限する、P6-05c/d）。P6-05b の
  実機再検証は第7弾。子項目合格は記録しない。

- **VXLAN トンネル終端への NAT44 identity mapping**
  （agent、パッチ119、Phase 6 第5弾の発見事項
  F24）：WAN アドレス宛の inbound VXLAN が、VXLAN
  decap の前に NAT44 out2in feature で未変換として
  落とされ（`nat44-ed-out2in-slowpath no
  translation`）、VPP プレーンのトンネルは隣接解決
  しませんでした（P6-05b）。抽出済みピン留め VPP
  27.02 で再現・修正確認済み（packet-generator
  注入：mapping 無しで drop、有りで decap＋ICMP
  応答。再追加 -81、再削除 -6）。変換層は組織
  VXLAN ポートと各トンネルの実効ローカルポートに
  ついて、NAT44 out feature を持つ全 WAN へ
  `nat44 identity-mapping <wan> udp <port>` を
  生成します——原典 agent の `add-vxlan-config`
  機構をトンネル毎の `dstPort` へ拡張した形です。
  VPP の全トンネルモードは VXLAN underlay 上に
  乗る（PSK/IKEv2 の GRE+IPsec はその内側）ため、
  他の終端 mapping は不要です。カーネルプレーンは
  無関係です（masquerade は postrouting のみ）。
  P6-05b の実機再検証は第6弾で、子項目合格は
  記録しません。
- **VPP CLI の引数形状：パラメータによるトンネル削除、
  `protect add`、`integ-`、IKEv2 プロファイル名**
  （agent、パッチ118、Phase 6 第4弾の発見事項 F20
  のフォローアップ）：ピン留め VPP 27.02 への
  プローブ（agent と同じくコマンド毎に個別の
  `vppctl` 起動。`vppctl` はエラーでも終了コード
  0 のため stdout のテキストで判定）で、F20 監査
  では見えなかった引数形状の不一致の族が見つかり
  ました——あの監査はハイフン／アンダースコアの
  トークン綴りのみが対象で、「他の不一致は無し」
  という文は引数形状・動詞順序・名前の文字集合に
  ついては本項で置き換えられます。ピン留め VPP に
  名前のみのトンネル削除は無く、VXLAN／GRE の削除
  は作成形式に `del` を付け同一性パラメータを
  繰り返す形（VXLAN は src／dst／`src_port`／vni。
  `dst_port` は同一性でないため削除では省略。GRE
  は src／dst／`teb`）、ループバック削除は
  `delete loopback interface intfc loop<N>`、IPsec
  保護は `ipsec tunnel protect add <gre> sa-in ..
  sa-out ..` で解除は引数なしの `protect del
  <gre>`、SA の完全性トークンは `integ-alg`／
  `integ-key`（backend のフィールド名は `integr-*`
  のまま）、anti-replay 行は `ikev2 profile set
  <name> anti-replay-window 512`、CLI のプロファイル
  名は英数字と `_` のみのため VPP の IKEv2
  プロファイルはバイナリ API の add／set／del 行と
  CLI 行を通して `tunnel-<id>` から `tunnel_<id>`
  へ改名されます（カーネルの strongSwan 接続名は
  ハイフンのまま。制約は VPP CLI 限定のため）。
  同一集合内の削除はパラメータ削除を描画し
  （トンネル記録が同一性パラメータを保持。新しい
  永続ストアは無し）、SA／GRE 削除の前に保護を
  解除します。plan 撤回は置き換えられた作成行を
  解析し——両ポート綴りに対応するため F20 以前の
  plan も撤回できます——同じ削除を合成します。
  正規化パラメータが結果 plan と同一のトンネル
  （綴りアップグレードの場合）は削除しない
  ガード付きで、存続する GRE が保護を失う場合は
  `protect del` を合成します。dump プローブ
  `show fib entries` は `show fib entry` になり
  （隣の `paths`／`path-lists` 形式は未プローブで
  描画のまま）、撤回／適用の冪等マーカーには
  プローブ実測テキスト（`doesn't exist`、撤回時の
  SA／protect の `failed: -6`、適用時の SA 再追加
  `failed: -116`）が従来どおり意図ゲート付きで
  加わります。検証はピン留め VPP プローブと agent
  unit テスト（描画、旧綴り含む撤回合成、同一
  パラメータ・ガード、protect 合成、マーカー分類）
  まで。ライブ確認は Phase 6 第5弾に残り、登録簿
  項目は閉じません。

- **Phase 6 netns ラボ：veth オフロードを無効化し、
  AF-XDP 脚が部分チェックサムを見なくなりました**
  （ラボスクリプト＋ランブック、パッチ117、Phase 6
  第4弾の発見事項 F22）：第4弾の AF-XDP 上 NAT44
  経由 TCP は接続できませんでした（client2 の SYN
  チェックサム不正、SYN-ACK 無し、iperf3 v4/v6
  タイムアウト、ICMP は正常）。切り分けの結果、
  製品欠陥ではなくラボ起因でした。捕捉した
  チェックサムフィールドは再送を跨いで凍結しており、
  `CHECKSUM_PARTIAL` の疑似ヘッダ和に NAT44 増分
  更新を適用した値とちょうど一致します——namespace
  のカーネルが veth 上で TCP/UDP チェックサム完成を
  受信側に委ね、AF-XDP プログラムがホストスタックの
  完成前にフレームを取り、VPP が部分フィールドを
  完全なチェックサムとして更新しました（カーネル脚
  P6-03c が通ったのはホストスタックがメタデータを
  理解するため。実 NIC はワイヤ上で完成させます）。
  `scripts/phase6-netns.sh setup` は全てのラボ veth
  端で tx チェックサム／TSO／GSO／GRO を無効化し
  （実行毎に再主張、明示的失敗）、ランブック12.3節
  に機構・脚前確認・F23候補の順序規則（ラボ再作成
  後の VPP 再起動。agent 側検知は登録簿の判断事項
  として残置）を記し、`scripts/test-phase6-netns.sh`
  が setup を stub テストします。製品コードの変更は
  ありません。ライブ確認（P6-03b/04b の iperf3
  完走）は Phase 6 第5弾に残り、登録簿項目は
  閉じません。

- **NAT44 有効化が NAT44 操作のたびに再主張されます**
  （agent、パッチ116、Phase 6 第4弾の発見事項
  F19）：パッチ111は NAT44-ED プラグインを agent
  プロセス毎に1回だけ有効化していたため、稼働中の
  agent の下で VPP が再起動すると（ED-13 watchdog
  のシナリオ）NAT44 が無効のまま残り、agent も
  再起動するまで全ての NAT44 適用が retval -126
  で 502 になっていました。有効化済みへの再有効化
  は -170 を返し（抽出済みピン留め VPP 27.02 で
  プローブ実測、F16 と同様）既に成功として分類
  されているため、有効化は削除を含め NAT44 の
  feature／interface-address／static-mapping
  操作のたびに再主張されます——F18/F21 の再主張
  パターンです。VPP 再起動で黙って消える
  「1回だけ」／記録状態の同種監査では、さらに
  2件を本パッチで修正しました：再起動を跨いで
  陳腐化した記録 ACL インデックス（置換が -6 を
  返す、プローブ実測）は全適用を失敗させ続けず
  新規作成し直し、変化のないアプリケーション
  識別の望ましい状態は記録 classify テーブルを
  `classify_table_ids` に対して検証し、消えて
  いれば分類を未プログラムのまま黙って残さず
  全体を再構築します。QoS、LAN NAT、IKEv2/VRRP、
  ホストコマンド（nft/tc/sysctl）、FRR、zebra-rs
  の状態はフル同期で既に再主張されます。
  multilink の記録状態収束、NetworkManager の
  記録照合、swanctl の変更時ロード、delta
  モードのホスト行は同種として登録簿（ED-02）に
  本パッチ未修正として残ります。検証は3件とも
  再起動を模した fake socksvr テストとピン留め
  ツリーへのプローブまで。ライブ確認（VPP
  再起動後、agent 再起動なしの適用）は Phase 6
  第5弾に残り、登録簿項目は閉じません。

- **linux-cp のアドレス同期（`lcp-sync`）が全 VPP
  プレーンで有効になりました**（agent＋
  `ansible/edge/`、パッチ115、Phase 6 第4弾の
  発見事項 F21）：どこでも有効化されていなかった
  ため、linux-cp の tap（`vpp<N>`）にアドレスが
  無く、FRR 静的経路のネクストホップが解決せず、
  経路は inactive のまま VPP FIB に決して入って
  いませんでした（P6-03b/04b。第4弾で手動の
  `lcp lcp-sync on` により経路・ping v4+v6・
  NAT44・firewall が通ることを確認）。F18 に倣い
  両層がそれぞれの半分を持ちます。描画される
  `startup.conf` が3つの VPP プレーン全て（DPDK、
  AF-XDP、ED-18a ハイブリッド。linux-cp ペアは
  3プレーン全てで作成されます）に
  `linux-cp { lcp-sync }` を持ち VPP 起動のたびに
  効き、agent は VPP プレーンの適用／フル同期の
  先頭で `lcp lcp-sync on` を再主張するので、その
  設定なしに起動した VPP も次回同期で回復し、
  黙って残り続けることはありません。ピン留め
  VPP 27.02 には本体の同期スイッチのバイナリ API
  メッセージが無く（あるのは
  `lcp_sync_unnumbered_set` のみ）、再主張の手段は
  CLI です。インタフェース名を指定せずホスト
  netdev には触れず（管理インタフェース／
  `tailscale0` は無関係）、再主張が拒否されれば
  行を名指しして適用が失敗し、plan 状態は一切
  適用されません。検証は agent の再主張／
  プレーン限定／失敗テストと Ansible 描画
  チェック（`scripts/test-af-xdp-ansible.sh`、
  `scripts/test-af-packet-wan-ansible.sh`、VPP
  3プレーン分）まで。ライブ確認は Phase 6 第5弾に
  残り、登録簿の項目は閉じません。

- **VXLAN トンネルのポートがピン留め VPP の
  アンダースコア構文になりました**（agent、
  パッチ114、Phase 6 第4弾の発見事項 F20）：
  変換層は `create vxlan tunnel … src-port <port>
  dst-port <port>` と描画していましたが、ピン留め
  VPP 27.02 の構文は `src_port`／`dst_port` で
  ハイフン形は parse error になるため、ポート付き
  VXLAN トンネルは VPP データプレーンで決して
  作成できませんでした（P6-05b）。描画と、誤った
  形を固定していた unit fixture を修正し、agent の
  他の全 VPP CLI 描画についてもハイフン／
  アンダースコアの不一致をピン留めツリー（help
  文字列とローカルのピン留め VPP プローブ）に対して
  監査しました。他のハイフン／アンダースコア
  不一致はありませんでした。検証は修正した fixture
  とピン留めツリーへのプローブ（ハイフン形は
  parse error、アンダースコア形はトンネル作成成功）
  まで。ライブ確認は Phase 6 第5弾に残り、登録簿の
  項目は閉じません。

- **AF-XDP ホスト netdev が管理的に up されるように
  なりました**（agent＋`ansible/edge/`、パッチ113、
  Phase 6 第3弾の発見事項 F18）：プレーン切替後も
  AF-XDP ホストインタフェースが link-DOWN のまま
  残っていました。XDP は attach 済みで全同期が成功を
  報告する一方、VPP の送信が失敗していました。
  カーネル所有の netdev を up する仕組みが Ansible にも
  agent にも無かったためです。ED-18a の af-packet WAN
  準備に倣い、両層がそれぞれの半分を持ちます。
  `reflexion-af-xdp` oneshot が VPP 起動前（ブートと
  playbook 実行時）に `edge_af_xdp_interfaces` の
  netdev だけを up し（プレーン切替・teardown で除去）、
  リストは agent にも渡され
  （`REFLEXION_AF_XDP_INTERFACES`）、agent が適用／
  フル同期のたびに link-up を再主張します。後から
  落ちたリンクも黙って残らず回復します。ED-18a の
  af-packet WAN netdev にも同じ適用時再主張を
  適用しました。触れるのは明示リストだけです。
  管理インタフェース・`lo`・`tailscale0` は playbook
  チェック・oneshot・agent の各層で名指し拒否され、
  空の AF-XDP リストはインタフェース無し適用ではなく
  拒否になります。検証は agent の選択／再主張／管理除外
  テストと `scripts/test-af-xdp-ansible.sh`（描画、
  stub `ip` 挙動、拒否 fixture）まで。ライブ確認は
  Phase 6 第4弾に残り、登録簿の項目は閉じません。

- **VPP バイナリ API の再適用が冪等分類されるように
  なりました**（agent、パッチ112、Phase 6 第3弾の
  発見事項 F17）：初回以降の全同期が
  `nat44_add_del_interface_addr` の retval -81
  `VALUE_EXIST` で失敗していました（HTTP 502、経路が
  インストールされず P6-03b/04b/05b がブロック）。
  agent が行う全バイナリ API 呼び出しについて抽出済み
  ピン留め VPP で追加／再追加／削除／再削除を実測し、
  中央分類（呼び出し＋意図＋retval）で
  既に望ましい状態にある応答を成功として扱います。
  static-mapping と policer の追加（-116 ではなく
  -81）、classify テーブル削除と policer-classify
  detach（-65）、IKEv2 プロファイル追加／削除（-1）を
  含み、実設定誤りを示す retval はエラーのままです。
  プローブでは IKEv2／policer の `name` フィールド
  （`string[64]`）と ACL リストの `n_input` バイトの
  符号化誤り（応答なし）も見つかり、合わせて修正
  しました。検証は表駆動の監査テスト、fake socksvr
  に対する NAT44 再適用テスト、ピン留めツリーへの
  プローブまで。ライブ確認は Phase 6 第4弾に残り、
  登録簿の項目は閉じません。

- **VPP NAT44 の適用が NAT44-ED プラグインを先に有効化する
  ようになりました**（agent、パッチ111、Phase 6 第2弾の
  発見事項 F16）：AF-XDP DIA 適用が、インタフェース・
  アドレス・linux-cp tap の適用後に
  `vpp api call failed with retval -126` で決定的に失敗し、
  NAT44 と経路がインストールされませんでした
  （P6-01c/03b/04b/05b）。ピン留め VPP は NAT44-ED
  プラグインを無効状態でロードし、
  `nat44_ed_plugin_enable_disable` が走るまで全 NAT44
  呼び出し（DIA 順序では先頭の
  `nat44_interface_add_del_feature`）が
  `VNET_API_ERROR_UNSUPPORTED`（-126）を返します。agent は
  これを送っていなかったため、AF-XDP 固有ではなく
  プレーン非依存（どの VPP プレーンでも最初の NAT44
  適用）の欠陥でした。プロセスの最初の NAT44 操作が
  プラグインを有効化します（endpoint-dependent、既定
  VRF・セッションサイズ。稼働中 VPP に対する agent
  再起動では有効化済み -170 を許容し、削除も同じゲートを
  通ります）。バイナリ API のエラーは全てメッセージ名を
  名指しし（agent が扱うコードはシンボルも）、
  static-mapping のタグはピン留め定義どおり固定
  `string[64]` で符号化します（長さ前置文字列では
  メッセージが 60 バイト不足し応答がありませんでした）。
  検証は、ピン留めビルドどおりに応答する fake socksvr
  に対するエラー文脈・NAT44 順序テスト、vppgen バイト
  fixture、抽出済みピン留め 27.02 ツリーへのバイナリ API
  プローブ（有効化前 feature/address が -126、後が 0、
  再有効化 -170、修正後 static mapping 0）まで。VM 上の
  ライブ確認（AF-XDP DIA 適用と P6-01c/03b/04b/05b 脚）は
  Phase 6 第3弾に残り、登録簿の項目は閉じません。

- **トンネル経由の静的経路がトンネルデバイスに束縛される
  ようになりました**（agent、パッチ110、Phase 6 第2弾の
  発見事項 F15）：ゲートウェイがトンネル対向の経路が、
  管理ワークフローが名指しする物理 WAN に束縛され、
  `ip route 192.168.60.0/24 10.100.0.5 p6-wan-a` と描画
  されていました。ネクストホップが WAN サブネット上に
  ないため決してインストールされず、トンネルデバイス
  自体を名指しする形（`ifname: fwvx1`）は未知の dev_id
  として拒否されていました。経路束縛表には物理
  インタフェースしか無く、sync set では経路 verb が
  トンネル verb より先に来るためです。トンネルデバイス
  参照（`fwvx<N>`／`fwg<N>`）は現在 `finish` でその
  トンネルのルーティングホスト（カーネル系プレーンでは
  トンネルデバイス自体、VPP プレーンではその loopback
  ペア。zebra-rs も同じ束縛を運びます）に解決し、set に
  無いトンネルを名指しする参照は引き続き未知の dev_id
  として拒否します。接続サブネットにゲートウェイを
  含まないインタフェースへ明示束縛されたゲートウェイは、
  含む接続インタフェース／トンネルへ注記付きで再束縛
  します。束縛は結果 set のインタフェースとトンネル
  だけを名指しするため、F5 の管理経路安全性は保たれます。
  検証は VXLAN／GRE の変換 fixture（明示トンネル参照と
  第2弾の WAN 束縛形、FRR と zebra-rs）、未知
  インタフェース拒否、管理除外／on-link／重複サブネット
  の回帰までで、カーネルトンネル脚（P6-05c/d、手動投入
  でなく管理経路）の実機再検証は Phase 6 第3弾、登録簿の
  項目は閉じません。

- **カーネルのアドレス適用／撤回が再び冪等になり、失敗した
  適用が nft テーブルを落とさなくなりました**（agent、
  パッチ109、Phase 6 第2弾の発見事項 F14）：F5 の冪等性
  分類はエラーテキストを大文字小文字区別で照合し、不在
  アドレスの形状を名指ししていなかったため、2回目の適用が
  `Error: ipv6: address already assigned.`（マーカーは
  大文字始まりで、実物は小文字）で 502 失敗し、撤回が
  `ipv6: address not found.`／`ipv4: Address not found.`
  で失敗しました。カーネル脚では再適用のたびに手動の
  `addr6` 削除が必要でした。分類は現在、意図でゲートした
  大文字小文字不区別の単一分類器で、実ターゲットのホスト
  コマンド（address、link、tunnel、tuntap、route、rule、
  xfrm、nft、tc。`sysctl -w` と読み取り専用コマンドは
  何も許容しません）とカーネル multilink 操舵で共有します。
  再構築管理の族も失敗時に安全に収束します：撤回失敗時は
  nft も tc も再構築せず（記録された旧プランと一致する
  旧テーブル／ツリーが残ります）、tc を nft より先に
  再構築し、nft 再構築の失敗時は旧テーブルを復元します。
  検証は第2弾の正確な文字列による分類 fixture、適用→
  適用と撤回→撤回の DIA fixture、撤回失敗／nft 再構築
  失敗／tc 再構築失敗の状態整合 fixture までで、実機
  再検証は Phase 6 第3弾、登録簿の項目は閉じません。

- **Edge Ansible の VPP プラグイン導入とロード検証が
  成功できるようになりました**（Edge Ansible、パッチ108、
  Phase 6 第2弾の発見事項 F12/F13）：プラグイン導入タスクが
  manifest の `sha256:<64桁hex>` を
  `ansible.builtin.copy` の `checksum` に渡していましたが、
  これはアルゴリズム選択子の無い SHA1（40桁hex）専用のため、
  転送が無事でも VPP プレーンの実行は毎回プラグイン導入で
  失敗していました。sha256 はコピー後に `stat` の
  `checksum_algorithm: sha256` で検証し、不一致時は
  ファイルを名指しして失敗します。再起動後の
  `show plugins` 検証は、出力の空行で `until` 式が
  クラッシュし、番号付きエントリからはプラグイン名でなく
  番号を集める形でした。現在は名前をシェル側で抽出し
  （番号付き・番号なし両形式、空行・ヘッダ行は無視）、
  リストとして比較します。検証は新規 fixture スクリプト
  （`scripts/test-vpp-plugin-ansible.sh`）で、`setup.yml`
  から実タスクを抽出して stub プラグインと第2弾の出力形状の
  stub `vppctl` に対して実行します（導入、冪等な再実行、
  改変された配置先の復元、manifest 不一致の失敗、
  プラグイン欠落・空出力で名前を挙げる失敗）。実機再検証は
  Phase 6 第3弾（P6-01a/01c 収束）で、登録簿の項目は
  閉じません。

- **デバイスドキュメント書き込みが並行遷移を復活させない**
  （backend、パッチ106）：デバイスドキュメントの全 writer が
  レコードを読み、ペイロードを編集し、全体を書き戻していた
  ため、並行遷移より前に読んだ writer が古いスナップ
  ショットを上書きしていました。顕在化したのはトークン
  ローテーション（F10）で、セッション teardown の
  `isConnected` 書き込みが promotion の後に着地し、置換済みの
  `deviceToken`／`tokenRotation: delivered` 状態を復活させて
  ローテーションが未完了のまま止まる（e2e テストも flaky
  になる）ことがありました。全 device writer は store 層の
  原子的 read-modify-write（`Store::mutate_device`）経由に
  なりました。

- **実インタフェース／トンネル統計が端から端まで通る**
  （agent＋backend＋frontend、パッチ90、Phase 6 発見事項
  F7）：agent の `get-device-stats` 応答は全インタフェース
  0 カウンタで `tunnel_stats` は空、backend 変換は報告値を
  累積カウンタとして扱い（ワイヤ形状は期間デルタ）、
  エントリに乗る healing／リンクモニタ／health 状態を
  落とし、組織サマリーは running デバイス・トンネル
  カウンタ・トラフィックを 0／空に固定していました。
  現在は適用済み plan が報告対象インタフェース（`devId`
  キー）とトンネル（トンネル番号キー）にカウンタを持つ
  デバイスを記録し、agent は VPP カウンタを
  `vppctl show interface` から、カーネルカウンタを
  `/sys/class/net` 統計から読み、永続化した前回サンプル
  とのデルタを報告し（デバイス再作成によるカウンタ
  リセットは再作成以降のトラフィックを報告）、品質
  モニタの新しい測定がある時はトンネルの
  `status`/`rtt`/`drop_rate` を付けます。backend は
  レートをデルタ／期間として保存し（`rx_bps`/`tx_bps`
  は fork と同じくバイトレートのまま）、
  healing/wan_monitoring/health を保存エントリに保持し、
  healing とルータ状態をデバイスドキュメントへ、
  トンネル status をトンネルドキュメントへミラーし、
  サマリーは running デバイスを数え、アクティブ
  トンネルを fork 方式（connected / notConnected /
  pending / unknown）で分類し、月次トラフィックを
  保存レートから積分します。フロントエンドはトンネル
  分類、接続性ダッシュボードの healing 列、インタ
  フェースの隣のトンネル byte/packet チャートを表示
  します。単体・変換・contract テストのみで、VM 上の
  実カウンタ増減は次 Phase 6 トランシェ、登録簿項目は
  閉じません。
- **DPDK の vfio-pci バインドが再起動を跨いで永続化**
  （Edge Ansible、パッチ88、Phase 6 発見事項 F2）：
  `dpdk_mode=vm-nic` のバインドは playbook 実行時の
  操作（modprobe＋driver_override）だけだったため、
  再起動後にデータ NIC はドライバ無しになり、VPP は
  `local0` のみで起動しました。現在は
  `modules-load.d` が起動時に `vfio-pci` をロードし、
  `reflexion-vfio-bind` oneshot が設定済み
  `vpp_pci_devices` を VPP の前に収束的・冪等に
  バインドします（以前の実行がバインドしたが設定から
  外れたデバイスはカーネルドライバへ戻り、管理
  インタフェースは `edge_mgmt_interface` 指定または
  デフォルト経路保持により名指しで拒否）。
  `vpp.service` の drop-in が VPP に同ユニットを
  `Require` させるため、デバイス欠落時は VPP が
  インタフェース無しで走らず、デバイスを名指しして
  失敗します。デバイス無しの `vm-nic` は事前に拒否。
  hugepages は既に永続化済み（`sysctl.d`）。
  teardown はユニット・drop-in・モジュールロード・
  スクリプトを除去してからカーネルドライバへ戻します。
  VM（virtio）と baremetal で同じ機構。baremetal の
  noiommu 拒否は維持。Ansible 構文／描画と
  fake-sysfs スクリプトチェックまでで、実再起動での
  再検証（P6-02a）は次トランシェ。登録簿の項目は
  閉じません。
- **reflexion VPP プラグインが出荷・配備され、使用時
  のみ触れられる**（パッケージング＋Edge Ansible＋
  agent、パッチ87、Phase 6 発見事項 F6）：LAN NAT
  （`reflexion_lannat_plugin.so`）と multilink
  （`reflexion_fwabf_plugin.so`）のプラグインは
  リリース tarball にも Edge Ansible の配備にも無く、
  VPP 起動テンプレートも有効化しておらず、agent は
  VPP apply のたびに LAN-NAT プラグイン状態を dump
  していたため、LAN-NAT ポリシーの無い DIA set が
  プラグイン無し VPP 上で、インタフェースを部分的に
  設定した後に apply 途中で失敗していました。今は
  `scripts/build-vpp-plugins.sh` が両プラグインを
  抽出済みピン留め VPP ツリー（`REFLEXION_VPP_PREFIX`）
  に対してビルドし、エッジ tarball の
  `vpp-plugins/` へ、VPP ビルドと各プラグインの
  sha256 を記録した `manifest.json` とともに入れます
  （各 `.so` がそのビルドの版数文字列を持つことも
  検証）。ツリーの無いパッケージング環境は明示的に
  オプトアウトしなければならず
  （`REFLEXION_SKIP_VPP_PLUGINS=1`、GitHub リリース
  ワークフローがこれを使用）、その場合 manifest が
  欠落を宣言します。CI でのプラグインビルドは OP-07
  の未決サブ項目として記録しました。Edge Ansible は
  何かをインストール／再起動する前に manifest を
  `vpp_version` ピンと照合し（欠落・skip 宣言・版数
  不一致は対処法を名指しして失敗）、プラグインを
  チェックサム検証付きで VPP のプラグインディレクトリ
  へ入れ、`startup.conf` で有効化し、再起動後に
  `show plugins` に載ることを検証し、teardown で
  除去します。`reflexion_vpp_plugins_required=false`
  はプラグイン無しの VPP プレーンを承知で配備する
  ためのものです。agent は設定が各プラグインを
  使う時だけ触れ（結果／撤回 plan の LAN NAT 規則
  または適用状態 marker、希望／記録済み multilink
  リンク・ポリシー。統計収集含む）、何かを設定する
  前にサーバのメッセージ表でプラグインの存在を
  事前検査し、欠けた `.so` を名指しして綺麗に
  失敗します。コード・パッケージング・Ansible
  チェックまでで、実配備と再検証は次トランシェ、
  登録簿の項目は閉じていません。
- **カーネルプレーンが転送し、addr6 を設定し、LAN
  トラフィックを WAN へ NAT する**（agent＋backend＋
  Edge Ansible、パッチ86、Phase 6 発見事項 F3+F4）：
  カーネル変換は IPv4 インタフェースアドレスしか
  設定せず、`addr6` はパース・保存されても描画されず、
  `net.ipv4.ip_forward`／
  `net.ipv6.conf.all.forwarding` は 0 のままで、一般
  outbound NAT も生成されなかったため、LAN 送信元は
  無変換で出て、通過トラフィックはエッジ自体が応答
  する一方で黒穴化していました。plan はルーティング
  される set（LAN+WAN、トンネル、静的経路。IPv6 を
  含む set では IPv6 も）に対して転送 sysctl の意図を
  持ち、`addr6` をホストインタフェースへ設定し
  （addr6 のみのインタフェース含む）、NAT 有効な各
  WAN インタフェースへ束縛した LAN サブネット限定
  マスカレードを `reflexion` nftables テーブルに、
  個別の 1:1／ポートフォワード規則の後ろへ描画
  します。WAN NAT は原典エッジの既定（`wanNatEnabled`
  が false でない限り有効。backend は保存済み
  `wanNatEnabled`／`wanNatAddresses` を通し、プール
  アドレスは SNAT 送信元になります）に従います。
  所有分担：適用中 plan が要求する間は agent が実行時
  sysctl 値を所有し、撤回時に記録した元の値を復元
  します。Edge Ansible は永続ベースライン
  （kernel/cradle 選択時の
  `82-reflexion-forwarding.conf`、teardown で除去）を
  所有します。実ターゲットは管理インタフェースへ
  束縛された outbound NAT を拒否します。cradle は
  同じ描画で、開示付きホスト nftables フォールバック
  注記付きです（eBPF 転送トラフィックは netfilter を
  通りません）。VPP プレーンにも原典が add-interface
  時に適用する一般 NAT 設定（NAT44 feature in/out＋
  WAN インタフェースアドレスの NAT プール投入、
  `nat44_add_del_interface_addr`）が入りました。
  従来はポートフォワード／1:1 規則があるときだけ
  feature 行が出て、プール投入はありませんでした。
  コードとテストのみで、実機再検証は Phase 6 次
  トランシェ、登録簿の項目は閉じていません。
- **管理 apply がデータプレーンの request set を生成**
  （backend＋agent、パッチ84、Phase 6 発見事項 F1）：
  従来の apply は `{version, device, interfaces}` だけを
  送り、agent はそれを保存するだけで何も設定しなかった
  ため、管理ワークフローではエッジを設定できません
  でした。backend は保存済み設定から、fork のハンドラ
  順序で完全な `sync-device` request set を生成します
  （インタフェースと edge loopback、リンクモニタ、
  生成した PSK 鍵を永続化するトンネル、multilink／
  firewall／LAN-NAT／QoS ポリシー、traffic map、
  アプリケーション識別、applications、VRRP、healing）。
  変換できない保存設定は明示的に失敗し、agent に対応
  verb が無い通知ルール等は黙って落とさず件数を sync
  notes に開示します。登録時は fork 準拠で正規化した
  実インベントリ（WAN/LAN 判定、管理側既定値、metric
  自動採番）を保存し、agent は `get-device-info` で
  デフォルト経路 gateway を含むフルインベントリを
  報告、backend は接続時と apply 前にマージして
  placeholder インタフェースを実 NIC へ置換しつつ
  運用者設定を保持します。カーネル系 name-book は
  ライブインベントリから自動シードされます。コードと
  テストのみで、実機再検証は Phase 6 次トランシェ、
  登録簿の項目は閉じていません。
- **backend e2e テストのビルド**（`backend/tests/agent_e2e.rs`）：
  2か所の `AgentConfig` 構築に `machine_id_override: None` を
  渡すようになりました。このフィールドはパッチ57（AG-07）で
  追加されましたが、agent のみの変更では backend ゲートが
  走らなかったため、CI が捕まえるまでテストターゲットが
  コンパイル不能でした。pre-commit フックは今後、パス依存先が
  変わったときにも依存側クレートのゲートを走らせ
  （backend は api-client/agent/ml-core、frontend は
  api-client、agent は ml-core の変更で）、backend の CI
  ワークフローも `edge/ml-core/**` で起動します。
- **agent 自己アップグレード：`ETXTBSY` で spawn を再試行**
  （agent、割り込みパッチ122a、パッチ122で報告）：
  書き込んだばかりのバイナリの実行が間欠的に
  「Text file busy」で失敗していました——launcher が
  正常なアップグレードをロールバックし、staged
  バイナリの `--version` 確認がアップグレード自体を
  失敗させることもありました。書き手は既にハンドルを
  閉じており、busy の保持者は書き込み窓の間に別
  スレッドが fork した子で、自身の `execve` が閉じる
  まで書き込みディスクリプタを継承します。両 spawn
  箇所ともこの errno のみ最大2秒再試行し、それ以外の
  エラーと予算を超えた busy は既存の失敗経路のまま
  です。（割り込みパッチがパッチ122へ、パッチ123の
  文脈を壊さずに適用できるよう、この項目は本節末尾に
  追加しています。）

### Security

- **cradle fail-closedガード**（F76〜F78、本人決定2026-12-27）：
  desired集合にfirewall deny（inbound deny-all含む）／LAN-NAT 1:1・
  port-forward／tunnel（none・psk）／IKEv2（PSK・証明書）を含む
  cradle applyは、平文・未変換転送の代わりに形状を列挙して名指し
  拒否します。masquerade単独（`wanNatEnabled`既定含む）は開示＋
  様子見note付きで適用され、ガード対象と同居した場合のみ拒否
  されます。outbound permitのみ・空形状・`remove-*`撤回・
  DIA／IPv6／multilink／bridge形状・他プレーンは影響を受けません。
  実機再検証と橋渡しpuntプローブは第36弾です。

- **本番トークン秘密鍵の供給**（backend、OP-06）：backend は
  `USER_SECRET_KEY` / `DEVICE_SECRET_KEY`（またはローテーション
  スロット）が公開の開発用プレースホルダに明示設定されていると
  起動を拒否します。唯一の回避は専用フラグ
  `ALLOW_DEVELOPMENT_SECRETS=true` です。未設定の秘密鍵は初回
  起動時に OS の乱数生成器から生成され、SQLite データベースの
  隣の `reflexion-secrets.json` にモード 0600 で永続化されます
  （パスは `REFLEXION_SECRETS_FILE` で変更可）。環境変数と
  オーバーレイの値が優先し、両方の秘密鍵が供給されていれば
  ファイルには触れないため、管理 Ansible 経路は不変です。
  group/other が読める秘密鍵ファイルは起動を拒否します。
  ローテーションには前任キー用スロット
  （`USER_SECRET_KEY_PREVIOUS` / `DEVICE_SECRET_KEY_PREVIOUS`、
  管理 Ansible では `reflexion_*_secret_key_previous`）が付き、
  前任の秘密鍵で署名されたトークンは検証でき続け、新しい
  トークンは現行の秘密鍵で署名されます。手順はユーザーガイド
  §1.1 にあります。

### 現時点の既知の制限

利用者向け部分集合は
[docs/compatibility.ja.md](docs/compatibility.ja.md#既知の制限)
に要約し、全登録簿は `docs/open-items.ja.md` です（本変更後
未決21件）。重いのは1つ：**エッジ転送は実トラフィックを
一度も運んでいません**——Phase 6（ED-02）が閉じるまで
データプレーンを本番検証済みと扱わないでください。
