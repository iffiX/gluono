#!/usr/bin/env bash
# The SFTP kind on a CI runner, through the runner's own OpenSSH client: an
# OpenSSH server on the runner's loopback, a key of the job's own, and the
# alias gluono-ci in the runner's ~/.ssh/config. After `gluono --dev init`,
# `gluono storage add --kind sftp` checks and adds the storage under --dev,
# then the suite of gluono/core/tests/backends_sftp.rs runs against it.
#
#   sftp_check.sh <gluono program>
#
# Linux and macOS start the system's sshd as the runner's account on port
# 2222. Windows installs and starts the system's OpenSSH server on port 22.
#
# Last, on macOS and Windows, the private key leaves ~/.ssh for the
# system's SSH agent, and `gluono storage list` runs as the service
# manager starts the service: a launchd agent on macOS, a process of its
# own on Windows. It writes the runner's ~/.ssh, and runs on a CI runner
# alone.
set -euo pipefail

[[ $# -eq 1 ]] || { sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
program="$1"
# Git's own ssh comes first on the PATH of Git Bash. A person's service
# finds the system's.
case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) export PATH="/c/Windows/System32/OpenSSH:$PATH" ;;
esac
work="$(mktemp -d "${RUNNER_TEMP:-/tmp}/glu032-sftp.XXXXXX")"
mkdir -p "$work/store" ~/.ssh
chmod 700 ~/.ssh
ssh-keygen -q -t ed25519 -N "" -f ~/.ssh/gluono_ci_key

# Prints a path as the system's own programs take it.
native() {
    if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi
}

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*)
        port=22
        account="$USERNAME"
        powershell -NoProfile -Command \
            'Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0 | Out-Null; Start-Service sshd'
        cp ~/.ssh/gluono_ci_key.pub /c/ProgramData/ssh/administrators_authorized_keys
        MSYS2_ARG_CONV_EXCL='*' icacls.exe 'C:\ProgramData\ssh\administrators_authorized_keys' \
            /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F' >/dev/null
        host_key=/c/ProgramData/ssh/ssh_host_ed25519_key.pub
        root="/$(native "$work/store")"
        known="127.0.0.1"
        ;;
    *)
        port=2222
        account="$(id -un)"
        sftp_server=""
        for candidate in /usr/lib/openssh/sftp-server /usr/libexec/sftp-server /usr/libexec/openssh/sftp-server; do
            [[ -x "$candidate" ]] && { sftp_server="$candidate"; break; }
        done
        [[ -n "$sftp_server" ]] || { echo "no sftp-server on this runner" >&2; exit 1; }
        ssh-keygen -q -t ed25519 -N "" -f "$work/host_key"
        cp ~/.ssh/gluono_ci_key.pub "$work/authorized_keys"
        printf '%s\n' \
            "Port $port" "ListenAddress 127.0.0.1" "HostKey $work/host_key" \
            "AuthorizedKeysFile $work/authorized_keys" "PasswordAuthentication no" \
            "KbdInteractiveAuthentication no" "UsePAM no" "StrictModes no" \
            "PidFile $work/sshd.pid" "Subsystem sftp $sftp_server" > "$work/sshd_config"
        /usr/sbin/sshd -f "$work/sshd_config" -E "$work/sshd.log"
        host_key="$work/host_key.pub"
        root="$work/store"
        known="[127.0.0.1]:$port"
        ;;
esac

echo "$known $(cut -d' ' -f1,2 "$host_key")" > ~/.ssh/gluono_ci_known_hosts
printf '%s\n' \
    "Host gluono-ci" "    HostName 127.0.0.1" "    Port $port" "    User $account" \
    "    IdentityFile $(native ~/.ssh/gluono_ci_key)" "    IdentitiesOnly yes" \
    "    UserKnownHostsFile $(native ~/.ssh/gluono_ci_known_hosts)" >> ~/.ssh/config

echo "== ssh $(ssh -V 2>&1), the storage at $root"
# Opens the SFTP subsystem once. Windows' ssh does not end at the end of
# /dev/null, so there a connection that lasts 20 s counts as made.
connect_once() {
    case "$(uname -s)" in
        MINGW* | MSYS* | CYGWIN*)
            timeout 20 ssh -o BatchMode=yes gluono-ci -s sftp </dev/null >/dev/null 2>"$work/ssh.err" ||
                [[ $? -eq 124 ]]
            ;;
        *) ssh -o BatchMode=yes gluono-ci -s sftp </dev/null >/dev/null 2>"$work/ssh.err" ;;
    esac
}
deadline=$((SECONDS + 60))
until connect_once; do
    if ((SECONDS >= deadline)); then
        cat "$work/ssh.err" >&2
        [[ -f "$work/sshd.log" ]] && cat "$work/sshd.log" >&2
        exit 1
    fi
    sleep 2
done

echo "== gluono storage add --kind sftp"
export GLUONO_DEV_ROOT="$work/dev"
"$program" --dev init --yes > /dev/null
# Git Bash turns an argument or a variable that starts with /D: into a path of
# its own. An SFTP path is the server's, and passes as it is.
MSYS2_ARG_CONV_EXCL='*' "$program" --dev storage add --kind sftp --host gluono-ci --path "$root" \
    --name ci-sftp --yes
"$program" --dev storage list | tee "$work/list.txt"
grep -q '^ci-sftp · sftp · sftp://gluono-ci.* · connected$' "$work/list.txt"

echo "== the suite of backends_sftp.rs"
MSYS2_ENV_CONV_EXCL=GLUONO_TEST_SFTP_PATH \
    GLUONO_TEST_SFTP_HOST=gluono-ci GLUONO_TEST_SFTP_USER="" GLUONO_TEST_SFTP_PORT="" \
    GLUONO_TEST_SFTP_PATH="$root" GLUONO_TEST_SFTP_BIG_BYTES=268435456 \
    GLUONO_TEST_SFTP_AT_ONCE_BYTES=4194304 \
    cargo test -p gluono --test backends_sftp -- --ignored --test-threads 1 --nocapture

# Prints the storage list of a program started as the service manager
# starts the service.
list_as_service() {
    case "$(uname -s)" in
        Darwin)
            local plist="$work/com.gluono.glu032-check.plist"
            printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
                '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">' \
                '<plist version="1.0"><dict>' \
                '<key>Label</key><string>com.gluono.glu032-check</string>' \
                "<key>ProgramArguments</key><array><string>$(cd "$(dirname "$program")" && pwd)/$(basename "$program")</string>" \
                '<string>--dev</string><string>storage</string><string>list</string></array>' \
                "<key>EnvironmentVariables</key><dict><key>GLUONO_DEV_ROOT</key><string>$GLUONO_DEV_ROOT</string></dict>" \
                "<key>StandardOutPath</key><string>$work/service_list.txt</string>" \
                "<key>StandardErrorPath</key><string>$work/service_list.txt</string>" \
                '<key>RunAtLoad</key><true/></dict></plist>' > "$plist"
            launchctl bootstrap "gui/$(id -u)" "$plist"
            local deadline=$((SECONDS + 60))
            until grep -q ci-sftp "$work/service_list.txt" 2>/dev/null; do
                ((SECONDS < deadline)) || break
                sleep 2
            done
            launchctl bootout "gui/$(id -u)/com.gluono.glu032-check" || true
            cat "$work/service_list.txt"
            ;;
        *)
            powershell -NoProfile -Command \
                "Start-Process -FilePath '$(native "$program")' -ArgumentList '--dev','storage','list' -WindowStyle Hidden -Wait -RedirectStandardOutput '$(native "$work/service_list.txt")'"
            cat "$work/service_list.txt"
            ;;
    esac
}

case "$(uname -s)" in
    Darwin)
        SSH_AUTH_SOCK="$(launchctl getenv SSH_AUTH_SOCK || true)"
        echo "== launchd's SSH_AUTH_SOCK: ${SSH_AUTH_SOCK:-none}"
        export SSH_AUTH_SOCK
        ;;
    MINGW* | MSYS* | CYGWIN*)
        powershell -NoProfile -Command \
            'Set-Service ssh-agent -StartupType Manual; Start-Service ssh-agent'
        ;;
    *)
        echo "== the SFTP kind passed on $(uname -s)"
        exit 0
        ;;
esac
echo "== the key in the SSH agent alone"
ssh-add ~/.ssh/gluono_ci_key
mv ~/.ssh/gluono_ci_key "$work/gluono_ci_key.moved"
sed -i.bak "s#IdentityFile .*#IdentityFile $(native ~/.ssh/gluono_ci_key.pub)#" ~/.ssh/config
list_as_service | tee "$work/service_check.txt"
grep -q '^ci-sftp · sftp · .* · connected$' "$work/service_check.txt"
echo "== the SFTP kind passed on $(uname -s)"
