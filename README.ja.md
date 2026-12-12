# reflexion

**reflexion**（Rust Enhanced FLEXIwan based Overlay Network）は、
flexiWAN の SD-WAN スタック（管理プレーン flexiManage とルータ
flexiEdge）を Rust でクリーンルーム再実装したものです。置き換え
対象のシステムとワイヤレベル・API レベルで互換を保つよう作られて
います。

このプロジェクトが存在する理由は、元のスタックのコストがもはや
機能ではなく保守にあるからです。Node.js の管理バックエンドと
Python のエージェントはそれぞれ大きな依存ツリーのセキュリティ
維持を抱え、データベースの MongoDB は SSPL で、multilink 機能の
心臓部にはクローズドソースの VPP プラグインがあります。reflexion
は同じシステムを、原典の実測挙動から固定した契約に対して、
コンポーネントごとに Rust で再構築し、閉じていた部分を開きます。

## flexiWAN から改善されている点

- **単一言語で依存面が小さい。** Node.js バックエンドと Python
  エージェントは Rust クレート（管理バックエンド、Dioxus
  フロントエンド、エージェント、VPP プラグイン）に置き換わり
  ました。2つの大きなインタプリタ依存ツリーのセキュリティ維持
  負担 — 本プロジェクトが再実装の理由として掲げたもの — が
  なくなります。
- **MongoDB も SSPL もなし。** ドキュメントストアは PostgreSQL
  + JSONB（キー列を抽出し、残りを MongoDB の形状を写した JSON
  列1つに持つ）です。小規模向けには SQLite 組み込みの単一
  バイナリ形態もあり、同じ `Store` 型が両方を担います。
- **フロントエンドは Web とデスクトップで単一コードベース。**
  管理 UI は Dioxus アプリケーションで、同じ Rust コードが
  ブラウザ（wasm）とデスクトップの両方にビルドできます。
- **multilink プラグインがオープンで仕様化されている。**
  flexiWAN の fwabf VPP プラグインはクローズドソースですが、
  reflexion は Rust で再実装しました（`vpp-plugin-multilink` と
  VPP 非依存の `ml-core`）。意味論は設計書に書き下され、
  fwabf 互換の CLI とバイナリ API、単体テストを備えます。
- **品質ベースルーティングがブラックボックスでなく文書化された
  モデルになった。** flexiWAN の QBR はドキュメント上「完全に
  自律的で閾値設定は不要」とだけ述べられ、式は閉じたプラグイン
  の中にあります。reflexion は閾値適格方式です。サービスクラス
  ごとの要件プロファイルの既定値は ITU-T G.1010 から導出し、
  実行時に差し替え可能で、フラッピング対策のヒステリシスを
  持ちます。管理画面の UX は flexiWAN のドキュメント通り閾値
  設定不要のままです — 表は利用者が触る設定ではなく組み込み
  既定値として出荷されます。
- **制御プレーンとデータプレーンが選択式。** ルーティング
  デーモンは FRR（vtysh テキスト）か zebra-rs（YANG 形状 YAML）、
  転送プレーンは VPP+DPDK、VPP+AF_XDP、カーネル FIB、cradle-rs
  （eBPF）から選べます。原典は組み合わせが固定でした。
- **コンポーネント単位のライセンス。** 単一の AGPL ではなく、
  各コンポーネントが出自に応じたライセンス（Apache-2.0 /
  AGPL-3.0-or-later）を持ち、ファイルごとに SPDX 1行ヘッダを
  付けています。`LICENSING.md` を参照してください。
- **API 契約がテストされる成果物になった。** 互換性は約束では
  なくゴールデンマスター（`reference/golden-master.yaml`:
  155操作・100パス・171スキーマ）であり、バックエンドの契約
  テスト、API クライアントのモデルテスト、フロントエンドが
  それに対して検証されます。

## 互換を維持しているもの

- Northbound REST API: ゴールデンマスターの全155操作。上流の
  OpenAPI が記述していない挙動も含みます（ログインは
  `POST /api/users/login`、JWT は `Refresh-JWT` レスポンス
  ヘッダで返る、`APIKEY` ヘッダ単独では認証にならない）。
- デバイスプロトコル: `POST /api/connect/register` での登録、
  WebSocket のデバイスチャネル、`{entity, message, params}` の
  ジョブ語彙、`sync-device` のリクエストセットモデル、そして
  原典エージェントの応答形式 — zlib+base64 圧縮
  （`compressed: 1`）と8192文字のチャンク分割を含みます。
- エージェントの設定フロー: 経路はルーティングデーモンが
  カーネル FIB に入れ、linux-cp 経由で VPP に届きます。原典
  flexiEdge が VPPSB の tap-inject で担っていた役割と同じです。

## コンポーネント

| コンポーネント | 内容 | ライセンス |
|---|---|---|
| `backend/` | 管理バックエンド（Northbound API、デバイスチャネル、ストア） | Apache-2.0 |
| `frontend/` | Dioxus の管理 UI（Web + デスクトップ） | Apache-2.0 |
| `api-client/` | Northbound API の手書き Rust クライアント | Apache-2.0 |
| `edge/agent/` | エージェント: 登録、チャネル、変換層、sync エンジン | AGPL-3.0-or-later |
| `edge/ml-core/` | multilink 選択エンジン（VPP 非依存） | AGPL-3.0-or-later |
| `edge/vpp-plugin-multilink/` | `reflexion-fwabf` VPP プラグイン（Rust） | AGPL-3.0-or-later |
| `ansible/edge/` | エッジホスト構築（Ubuntu 26.04 VM） | Apache-2.0 |

エージェント側の AGPL コンポーネントには flexiWAN（AGPL）の
エージェントから移植した部分が含まれ、プラグインは `ml-core` と
結合するため AGPL です。監査の全体は `LICENSING.md` にあります。

## ドキュメント

まずユーザーガイドを読み、開発者はアーキテクチャ（外部設計）と
内部設計の文書を読んでください。各文書には同じ内容の日本語版
（`*.ja.md`）があります。

| 文書 | 対象 |
|---|---|
| `docs/user-guide.md` | 運用者: 導入、エージェント CLI、管理ワークフロー、運用 |
| `docs/architecture.md` | 開発者: コンポーネント、契約、sync とプランのモデル、プレーン対応表 |
| `docs/internal-design.md` | 開発者: コンポーネント内部、完全な仕様への参照 |
| `docs/edge/phase5/phase5-design.md` | Phase 5 エージ設計（変換層、sync/適用層、プレーン選択） |
| `docs/edge/phase5/phase5-multilink-node-design.md` | multilink ノード仕様（意味論、CLI/API、G.1010 既定値） |
| `docs/edge/phase5/phase5-frr-vpp-sync-findings.md` | 原典 flexiEdge が FRR の経路を VPP に同期する仕組み（VPPSB） |
| `docs/edge/phase5/phase5-dataplane-comparison.md`、`phase5-dataplane-performance.md` | データプレーン比較と実測・文献ベースの性能ノート |
| `docs/golden-master-decisions.md`、`golden-master-diffs.md` | API 契約をどう固定したか、項目ごと |
| `docs/aikonlee-vs-upstream-diff.md` | 基準フォーク（aikonlee v6.5.1）と上流 flexiWAN v6.3.37 の差分 |
| `docs/auth-verification.md` | 原典バックエンドの認証挙動の実測 |
| クレートごとの `README.md` | コンポーネント単位の使い方と検証ノート |
| `docs/compatibility.md` | バージョニング、flexiWAN ベースライン、ピン留め版数、プレーン対応表、既知の制限 |
| `docs/sqlite-standalone.md` | SQLite 組み込みストア形態の実測フリート規模上限と、PostgreSQL へ移行すべき時点 |
| `CHANGELOG.md` | リリースノートと項目規律。初回タグまではプレリリース状態 |
| `docs/phase6-validation-runbook.ja.md` | Phase 6 実トラフィック検証：ラボトポロジ、順序付きテスト手順 P6-01〜P6-21、証拠と結果記録 |
| `docs/open-items.md` | 先送り・未決・未検証の全登録簿 |
| `LICENSING.md`、`reference/README.md` | ライセンス配置と参照素材の出所 |

設計文書が現在の仕様であり、`docs/` 配下の調査記録はその
根拠で、設計文書から参照されます。

## プロジェクトの状態

実装は開発環境において Phase 5 まで完了しています。バック
エンド、フロントエンド、API クライアント、エージェント（変換層、
sync エンジン、実 multilink ターゲット）、ml-core エンジン、
VPP プラグインが実装・テスト済みで、プラグインは VPP 26.06 と
ピン留めした 27.02 daily に対して、制御プレーンとエージェントの
バイナリ API 往復まで実地に動作確認しています。残るのは
Phase 6、実ハードウェア／実 VM での検証です — multilink
ノードを実トラフィックが流れること、物理 NIC での DPDK、
Edge Ansible の通し実行。それまではエージェントのデータ
プレーンを本番検証済みとは扱わないでください。プロジェクトの
履歴と日々の決定はメンテナのプロジェクトジャーナル
（`PLAN.md`、このリポジトリの外に保管）にあります。
