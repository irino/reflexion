# 認証の実挙動確認 — 検証手順（2026-11-27作成）

現行Backendが手元で動いた時に使う、認証まわりの確認手順。OpenAPI側は片付いており、ここでは実挙動だけを確かめる。

## OpenAPI側で確認済みのこと（再掲）

- 対象: `../reference/openapi-aikonlee-0fc7616.yaml`（96パス・operationId 150件）
- `security:` は150件すべて存在し、各ブロックは次の2行（OR）:
  - `- apiKey: []` — ヘッダ `APIKEY`
  - `- bearerAuth: []` — `bearerFormat: JWT`、`scheme: bearer`
- つまりOpenAPIの意味論では、**全オペレーションがJWTかAPIKEYのどちらか一方で認証可**。二者択一ではない。
- **ログインのオペレーションは無い**。`/login` 的なパスは無く、`/tokens` と `/accesstokens` は別物（組織トークン／アクセストークン管理）。
- スキーマだけ存在する:
  - `LoginRequest`: `username`（string、必須）、`password`（string、必須）
  - `LoginResponse`: `username`（string）のみ。トークン返却の形はこのスキーマからは分からない。
- 結論: JWTの取得経路はOpenAPIからは決められない。`backend/routes/*.js` か実挙動で探す。

## 前提（動かす側）

- 対象Backend（2026-11-28に確定）: 本人の **fleximanage-docker** で起動する構成を使う。実体は本人のGitLab Fork（gitlab.com/hirino/fleximanage、上流と同じとされる）をビルド時にcloneしたもの＋DocumentDB＋Valkey＋mailpit。aikonlee版ではないので、結果がaikonlee版OpenAPIと違う可能性は残る（その差自体が確認対象）。
  - 起動: リポジトリで `docker compose build` → `docker compose up -d`。本体はバージョン固定なしでcloneされるため、実施日と、可能ならcloneされた本体のコミットも記録する。
  - ポート: composeの公開は 3443 と 3000。`$BASE` はまず `https://localhost:3443`（自己署名証明書のため `curl -k` が要る想定）で試し、駄目なら 3000 側を確認する。環境変数 `PORT=443` との関係は起動ログで確認する。
- 依存: composeの4サービス（backend／documentdb／valkey／mailpit）が起動済みで、テスト用のユーザ／組織／APIキーが作れる状態。初期ユーザーの作り方はdockerリポジトリに記載が無いため、起動後に本体側の手順（登録画面／API）で作る。
- 本番の認証情報は使わない。ローカルのテスト用アカウントで試す。

## 手順

### 1. ログイン経路を発見する

OpenAPIに無いので、コード側から先に当たる:

```sh
grep -rn -i "login" backend/routes/ backend/services/ | head -50
grep -rn "LoginRequest\|LoginResponse" backend/ | head -20
```

候補のパス（例: `POST /api/login`、`POST /api/users/login` 等）が見つかったら、メソッド・パス・リクエストボディ（`LoginRequest` どおりか）・レスポンス（JWTはどのフィールドで返るか）をここに記録する。

### 2. JWTを取得する

```sh
curl -s -X POST "$BASE/<ログインのパス>" \
  -H 'Content-Type: application/json' \
  -d '{"username":"<テスト用>","password":"<テスト用>"}'
```

- 成功したら、返却されたトークン文字列を `$JWT` に入れる。トークンのフィールド名（`token` / `accessToken` 等）も記録する。
- 失敗したら、ステータスと本文を記録する（パス違い・ボディ違い・ユーザ未作成の切り分け材料になる）。

### 3. 同じエンドポイントを両方式で呼ぶ

判定に使うエンドポイントは読み取り系1つでよい（例: `GET /devices` または `GET /tokens`。実際のパスはOpenAPIの96パスに合わせる）。

```sh
# A. JWT（Authorization: Bearer）
curl -s -o /dev/null -w '%{http_code}\n' "$BASE/<エンドポイント>" \
  -H "Authorization: Bearer $JWT"

# B. APIKEY（ヘッダ APIKEY）
curl -s -o /dev/null -w '%{http_code}\n' "$BASE/<エンドポイント>" \
  -H "APIKEY: $APIKEY"

# C. 無認証（対照）
curl -s -o /dev/null -w '%{http_code}\n' "$BASE/<エンドポイント>"
```

### 4. 判定ルール

| A (JWT) | B (APIKEY) | C (無認証) | 結論 |
|---|---|---|---|
| 200 | 200 | 401/403 | OpenAPIどおり両方式可。Rust版も両方実装する |
| 200 | 401/403 | 401/403 | JWTのみ。APIKEYはOpenAPI上の記載のみ |
| 401/403 | 200 | 401/403 | APIKEYのみ。JWTはOpenAPI上の記載のみ |
| 401/403 | 401/403 | 401/403 | どちらも通らない。トークンの作り方・ヘッダ名・パスが違うので、手順1〜2に戻る |

- 401と403の区別も記録する（未認証か、権限不足か）。
- 両方式可だった場合、エラーレスポンスの形（`Error` スキーマどおりか）も1件だけ確認する。

## 結果の記録先

- このファイルの末尾に「実施日・対象Backend・ログインのパス・判定結果」を追記する。
- 判定が「両方式可」または「片方のみ」で確定したら、PLAN.md §6の「実挙動での裏取りはまだ」を「確認済み」に書き換える。
- ログイン経路が確定したら、Phase 1のgolden masterの差分項目として「ログイン操作をOpenAPIに追加する」をPLAN.md §6に追記する（OpenAPIには無い操作なので、golden master側で補う必要がある）。

## 実施日・結果

- 2026-11-28 実施（ホスト直接実行の公式Backend v6.3.37、~/flexiwan-native/）。結果は PLAN.md §6 末尾に記録。要点: ログインは POST /api/users/login、JWT は Refresh-JWT レスポンスヘッダで返却、Bearer で 200、APIKEY 単独は 401 で認証にならない。判定は「JWT のみ可」。登録→メール確認→ログインのフローも完走した。
