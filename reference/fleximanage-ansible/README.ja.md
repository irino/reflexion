# flexiwan-native の Ansible プレイブック

公式 flexiManage backend（v6.3.37）を、Docker を使わずホスト上に直接構築・
削除するためのプレイブック。

English version: [README.md](README.md)

## 前提

- Ubuntu 24.04 相当のホスト
- ansible-core（`sudo apt install ansible-core`）
- 実行ユーザは root か sudo 可能であること（apt を触るため）
- 外向きプロキシが必要な環境では、実行シェルの http_proxy 等をそのまま使う

## 使い方

```sh
cd ~/workspace/reflexion/reference/flximanage-ansible
ansible-playbook setup.yml      # 構築＋起動（冪等。再実行しても壊れない）
ansible-playbook teardown.yml -e confirm_teardown=yes   # 完全削除
```

- 配置先は既定で `~/flexiwan-native/`（`group_vars/all.yml` の
  `flexiwan_prefix` で変更可）
- バージョン類（Node 16.20.2、MongoDB 7.0.12、mailpit 1.34.0）も
  `group_vars/all.yml` で固定している
- 起動・停止は配置される `start.sh` / `stop.sh` でも可能

## 何をしているか（setup.yml）

1. プレフィックス配下のディレクトリ作成
2. redis-server を apt で導入（バイナリのみ使用し、データはプレフィックス内）
3. MongoDB 7.0 の公式 .deb を取得して導入（Ubuntu の apt には無いため）
4. Node 16 の tarball、mailpit のバイナリをプレフィックス内に展開
5. 公式ソース（gitlab の dev アーカイブ）を app/ に展開
6. `npm install` をホスト上で実行（コンテナ内では行わない）
7. configs.js の `local.flexiwan.com` を `localhost` に置換
   （/etc/hosts が書けない環境向け。それ以外の環境でも無害）
8. localhost 用の自己署名証明書を生成
9. mongod ×3 の設定を配置し、start.sh でレプリカセット初期化込みで起動

## 注意

- 公式ソースは dev ブランチのアーカイブで、コミット固定はしていない
