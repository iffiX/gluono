#!/usr/bin/env bash
# The SFTP kind on a CI runner, against an OpenSSH server on the runner's
# loopback: an account glu032ci that signs in with a password, and the
# runner's own account that signs in with a key that has a passphrase.
# After `gluono --dev init`, `gluono storage add --kind sftp` adds one
# storage of each, the first by the host key's fingerprint and the second
# by the runner's ~/.ssh/known_hosts, then the suite of
# gluono/core/tests/backends_sftp.rs runs against each.
#
#   sftp_check.sh <gluono program>
#
# Linux and macOS start the system's sshd as root on port 2222, with its
# own configuration. Windows installs and starts the system's OpenSSH
# server on port 22, and the runner's account, an administrator, takes its
# key from administrators_authorized_keys. It adds an account and writes
# the runner's ~/.ssh, and runs on a CI runner alone.
set -euo pipefail

[[ $# -eq 1 ]] || { sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
program="$1"
password='Glu032-ci-pass' # gitleaks:allow
passphrase='Glu032-key-pass' # gitleaks:allow
work="$(mktemp -d "${RUNNER_TEMP:-/tmp}/glu032-sftp.XXXXXX")"
# Prints the server's log when the check fails.
server_log() {
    if [[ -f "$work/sshd.log" ]]; then
        sudo tail -n 40 "$work/sshd.log" >&2
    elif command -v powershell >/dev/null; then
        powershell -NoProfile -Command \
            'Get-WinEvent -LogName OpenSSH/Operational -MaxEvents 40 | Format-Table -Wrap TimeCreated, Message' >&2
    fi
}
trap '[[ $? -eq 0 ]] || server_log' EXIT
mkdir -p "$work/store" ~/.ssh
chmod 700 ~/.ssh
ssh-keygen -q -t ed25519 -N "$passphrase" -f "$work/user_key"
ssh-keygen -q -t ed25519 -N "" -f "$work/other_key"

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
        cp "$work/user_key.pub" /c/ProgramData/ssh/administrators_authorized_keys
        MSYS2_ARG_CONV_EXCL='*' icacls.exe 'C:\ProgramData\ssh\administrators_authorized_keys' \
            /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F' >/dev/null
        MSYS2_ARG_CONV_EXCL='*' net.exe user glu032ci "$password" /add >/dev/null
        # The runner's sshd lets in only the groups its AllowGroups names.
        MSYS2_ARG_CONV_EXCL='*' net.exe localgroup glu032ssh /add >/dev/null
        MSYS2_ARG_CONV_EXCL='*' net.exe localgroup glu032ssh glu032ci /add >/dev/null
        if grep -qi '^AllowGroups' /c/ProgramData/ssh/sshd_config; then
            sed -i 's/^\(AllowGroups .*\)$/\1 glu032ssh/I' /c/ProgramData/ssh/sshd_config
            powershell -NoProfile -Command 'Restart-Service sshd'
        fi
        mkdir -p /c/glu032ci/store /c/glu032ci/readonly
        MSYS2_ARG_CONV_EXCL='*' icacls.exe 'C:\glu032ci\store' /grant 'glu032ci:(OI)(CI)F' >/dev/null
        MSYS2_ARG_CONV_EXCL='*' icacls.exe 'C:\glu032ci\readonly' /inheritance:r \
            /grant 'Administrators:(OI)(CI)F' /grant 'SYSTEM:(OI)(CI)F' /grant 'Users:(OI)(CI)RX' >/dev/null
        host_key=/c/ProgramData/ssh/ssh_host_ed25519_key.pub
        root="/$(native "$work/store")"
        password_root=/C:/glu032ci/store
        readonly_path=/C:/glu032ci/readonly
        # The runner's account is an administrator, who writes everywhere.
        key_readonly_path=""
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
        case "$(uname -s)" in
            Darwin)
                sudo sysadminctl -addUser glu032ci -password "$password" >/dev/null 2>&1
                # sshd lets in only the members of this group when it exists.
                if dscl . -read /Groups/com.apple.access_ssh >/dev/null 2>&1; then
                    sudo dseditgroup -o edit -a glu032ci -t user com.apple.access_ssh
                fi
                ;;
            *)
                sudo useradd -m glu032ci
                echo "glu032ci:$password" | sudo chpasswd
                sudo mkdir -p /run/sshd
                ;;
        esac
        sudo mkdir -p /tmp/glu032ci/store /tmp/glu032ci/readonly
        sudo chown glu032ci /tmp/glu032ci/store
        sudo chmod 755 /tmp/glu032ci /tmp/glu032ci/readonly
        ssh-keygen -q -t ed25519 -N "" -f "$work/host_key"
        cp "$work/user_key.pub" "$work/authorized_keys"
        printf '%s\n' \
            "Port $port" "ListenAddress 127.0.0.1" "HostKey $work/host_key" \
            "AuthorizedKeysFile $work/authorized_keys" "PasswordAuthentication yes" \
            "KbdInteractiveAuthentication no" "UsePAM yes" "StrictModes no" \
            "PidFile $work/sshd.pid" "LogLevel VERBOSE" "Subsystem sftp $sftp_server" > "$work/sshd_config"
        sudo /usr/sbin/sshd -f "$work/sshd_config" -E "$work/sshd.log"
        host_key="$work/host_key.pub"
        root="$work/store"
        password_root=/tmp/glu032ci/store
        readonly_path=/tmp/glu032ci/readonly
        key_readonly_path=/tmp/glu032ci/readonly
        known="[127.0.0.1]:$port"
        ;;
esac
host_key_text="$(cut -d' ' -f1,2 "$host_key")"
fingerprint="$(ssh-keygen -lf "$host_key" | cut -d' ' -f2)"
echo "== the server's host key $fingerprint, the storages at $password_root and $root"

# Waits until the server takes a TCP connection.
deadline=$((SECONDS + 60))
until (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; do
    if ((SECONDS >= deadline)); then
        [[ -f "$work/sshd.log" ]] && cat "$work/sshd.log" >&2
        exit 1
    fi
    sleep 2
done

echo "== gluono storage add --kind sftp, by a password and by a key"
export GLUONO_DEV_ROOT="$work/dev"
"$program" --dev init --yes > /dev/null
# Git Bash turns an argument or a variable that starts with /C: into a path of
# its own. An SFTP path is the server's, and passes as it is.
printf '%s\n' "$password" | MSYS2_ARG_CONV_EXCL='*' "$program" --dev storage add --kind sftp \
    --host 127.0.0.1 --port "$port" --user glu032ci --path "$password_root" --name ci-password --yes \
    && { echo "an unknown host key was trusted with --yes alone" >&2; exit 1; }
printf '%s\n' "$password" | MSYS2_ARG_CONV_EXCL='*' "$program" --dev storage add --kind sftp \
    --host 127.0.0.1 --port "$port" --user glu032ci --path "$password_root" --name ci-password --yes \
    --host-key "$fingerprint"
echo "$known $host_key_text" >> ~/.ssh/known_hosts
printf '%s\n' "$passphrase" | MSYS2_ARG_CONV_EXCL='*' "$program" --dev storage add --kind sftp \
    --host 127.0.0.1 --port "$port" --user "$account" --path "$root" --key-file "$(native "$work/user_key")" \
    --name ci-key --yes
"$program" --dev storage list | tee "$work/list.txt"
grep -q '^ci-password · sftp password · sftp://glu032ci@127.0.0.1.* · connected$' "$work/list.txt"
grep -q '^ci-key · sftp key · sftp://.* · connected$' "$work/list.txt"

# Runs the suite of backends_sftp.rs with the sign-in the arguments name.
suite() {
    MSYS2_ENV_CONV_EXCL='GLUONO_TEST_SFTP_PATH;GLUONO_TEST_SFTP_READONLY_PATH' \
        GLUONO_TEST_SFTP_HOST=127.0.0.1 GLUONO_TEST_SFTP_PORT="$port" \
        GLUONO_TEST_SFTP_HOST_KEY="$host_key_text" \
        GLUONO_TEST_SFTP_OTHER_KEY_FILE="$(native "$work/other_key")" \
        GLUONO_TEST_SFTP_BIG_BYTES=268435456 GLUONO_TEST_SFTP_AT_ONCE_BYTES=4194304 \
        "$@" cargo test -p gluono --test backends_sftp -- --ignored --test-threads 1 --nocapture
}
echo "== the suite of backends_sftp.rs, signed in by a password"
suite env GLUONO_TEST_SFTP_USER=glu032ci GLUONO_TEST_SFTP_PATH="$password_root" \
    GLUONO_TEST_SFTP_READONLY_PATH="$readonly_path" GLUONO_TEST_SFTP_PASSWORD="$password" \
    GLUONO_TEST_SFTP_KEY_FILE= GLUONO_TEST_SFTP_KEY_PASSPHRASE=
echo "== the suite of backends_sftp.rs, signed in by a key with a passphrase"
suite env GLUONO_TEST_SFTP_USER="$account" GLUONO_TEST_SFTP_PATH="$root" \
    GLUONO_TEST_SFTP_READONLY_PATH="$key_readonly_path" GLUONO_TEST_SFTP_PASSWORD= \
    GLUONO_TEST_SFTP_KEY_FILE="$(native "$work/user_key")" GLUONO_TEST_SFTP_KEY_PASSPHRASE="$passphrase"
echo "== the SFTP kind passed on $(uname -s)"
