# Ansible playbooks for flexiwan-native

Playbooks to build and remove the official flexiManage backend (v6.3.37)
directly on a host, without Docker.

Japanese version: [README.ja.md](README.ja.md)

## Prerequisites

- A host equivalent to Ubuntu 24.04
- ansible-core (`sudo apt install ansible-core`)
- The executing user must be root or able to use sudo (the playbooks use apt)
- If the environment requires an outbound proxy, the playbooks inherit
  `http_proxy` and related variables from the executing shell

## Usage

```sh
cd ~/workspace/reflexion/reference/fleximanage-ansible
ansible-playbook setup.yml      # Build and start (idempotent; safe to re-run)
ansible-playbook teardown.yml -e confirm_teardown=yes   # Remove everything
```

- The installation destination defaults to `~/flexiwan-native/` (can be
  changed via `flexiwan_prefix` in `group_vars/all.yml`)
- Versions (Node 16.20.2, MongoDB 7.0.12, mailpit 1.34.0) are also pinned
  in `group_vars/all.yml`
- The deployed `start.sh` / `stop.sh` can also be used to start and stop
  the stack

## What setup.yml does

1. Create the directories under the prefix
2. Install redis-server via apt (only the binary is used; its data stays
   inside the prefix)
3. Download and install the official MongoDB 7.0 .deb (MongoDB is not
   available from Ubuntu's apt repositories)
4. Extract the Node 16 tarball and the mailpit binary into the prefix
5. Extract the official source (an archive of the gitlab dev branch) into
   `app/`
6. Run `npm install` on the host (not inside a container)
7. Replace `local.flexiwan.com` with `localhost` in configs.js (for
   environments where /etc/hosts is not writable; harmless elsewhere)
8. Generate a self-signed certificate for localhost
9. Deploy the configuration for the three mongod instances and start
   everything via start.sh, including replica set initialization

## Notes

- The official source is an archive of the dev branch and is not pinned
  to a specific commit
