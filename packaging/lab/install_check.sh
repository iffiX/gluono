#!/usr/bin/env bash
# A real `gluono init` and `gluono deinit` on a lab machine, and what
# they leave in the account's home.
#
#   install_check.sh <NNN> <plain|systemd> <gluono program>
#
# plain    glu<NNN>-machine:new (machine.Dockerfile): no systemd, so the
#          install registers nothing and starts the service as a process
#          of its own, which the uninstall stops.
# systemd  glu<NNN>-machine:systemd (machine_systemd.Dockerfile on top of
#          the plain machine): systemd boots, `user` has a user manager,
#          and the install registers, turns on and starts the service.
#
# The images are built when missing. The program is copied to
# /opt/gluono/gluono and runs as `user`. The check prints each command's
# output and exit code, and the difference between /home/user before the
# install and after the uninstall: each directory, each file with its
# sha256, each link with its target. The container glu<NNN>-install is
# removed when the check ends. $GLUONO_LAB_CPUSET, when set, is the CPUs the
# images' builds and the container run on.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
SERVICE_WAIT=30

usage() {
    sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ $# -eq 3 && "$1" =~ ^[0-9]{3}$ && "$2" =~ ^(plain|systemd)$ ]] || usage
round="$1"
variant="$2"
program="$3"
label="gluono.lab=glu${round}"
container="glu${round}-install"

cpus=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_LAB_CPUSET")

build_image() {
    local tag="$1"
    shift
    if ! docker image inspect "$tag" >/dev/null 2>&1; then
        echo "building $tag" >&2
        docker build -q "${cpus[@]}" "$@" -t "$tag" "$HERE" >/dev/null
    fi
}

build_image "glu${round}-machine:new" -f "$HERE/machine.Dockerfile" --build-arg VARIANT=new
docker rm -f "$container" >/dev/null 2>&1 || true
trap 'docker rm -f "$container" >/dev/null 2>&1 || true' EXIT
run_as_user=(docker exec "$container")
if [[ "$variant" == systemd ]]; then
    build_image "glu${round}-machine:systemd" -f "$HERE/machine_systemd.Dockerfile" \
        --build-arg "BASE=glu${round}-machine:new"
    docker run -d "${cpus[@]}" --name "$container" --label "$label" --privileged --cgroupns=private \
        --tmpfs /run --tmpfs /run/lock "glu${round}-machine:systemd" >/dev/null
    run_as_user=(docker exec -u user -e XDG_RUNTIME_DIR=/run/user/1000 "$container")
    deadline=$((SECONDS + SERVICE_WAIT))
    until "${run_as_user[@]}" systemctl --user is-system-running >/dev/null 2>&1; do
        if ((SECONDS >= deadline)); then
            echo "no user manager after ${SERVICE_WAIT}s" >&2
            exit 1
        fi
        sleep 2
    done
else
    docker run -d --init "${cpus[@]}" --name "$container" --label "$label" "glu${round}-machine:new" >/dev/null
fi
docker exec -u root "$container" mkdir -p /opt/gluono
docker cp "$program" "$container:/opt/gluono/gluono"
docker exec -u root "$container" chmod 755 /opt/gluono/gluono

# Prints every directory, file and link under /home/user, one line each.
home_files() {
    docker exec "$container" bash -c 'cd /home/user && find . -mindepth 1 \
        \( -type f -printf "%p " -exec sh -c "sha256sum < \"\$1\" | cut -c1-16" _ {} \; \) \
        -o \( -type l -printf "%p -> %l\n" \) -o \( -type d -printf "%p/\n" \) | sort'
}

# Runs gluono as `user`, and prints its output and exit code.
step() {
    echo
    echo "== gluono $*"
    local code=0
    "${run_as_user[@]}" /opt/gluono/gluono "$@" || code=$?
    echo "== exit $code"
}

# Polls `gluono settings show` until a line matches, up to SERVICE_WAIT seconds.
wait_for_status() {
    local pattern="$1" deadline=$((SECONDS + SERVICE_WAIT))
    until "${run_as_user[@]}" /opt/gluono/gluono settings show | grep -E "$pattern" >/dev/null; do
        if ((SECONDS >= deadline)); then
            echo "no status line matches '$pattern' after ${SERVICE_WAIT}s" >&2
            exit 1
        fi
        sleep 2
    done
}

before="$(home_files)"
step init --yes
wait_for_status '^Service: .* Gluono '
if [[ "$variant" == systemd ]]; then
    echo
    echo "== systemctl --user status gluono.service"
    "${run_as_user[@]}" systemctl --user --no-pager status gluono.service | head -4 || true
fi
step settings show
step deinit --yes
deadline=$((SECONDS + SERVICE_WAIT))
until ! "${run_as_user[@]}" bash -c '(exec 3<>/dev/tcp/127.0.0.1/23245) 2>/dev/null'; do
    if ((SECONDS >= deadline)); then
        echo "the service still listens after ${SERVICE_WAIT}s" >&2
        exit 1
    fi
    sleep 2
done
if [[ "$variant" == systemd ]]; then
    echo
    echo "== systemctl --user list-unit-files gluono.service"
    "${run_as_user[@]}" systemctl --user --no-pager list-unit-files gluono.service || true
fi
# A command on the account the deinit left is refused.
step settings show
after="$(home_files)"
echo
echo "== /home/user before the init (<) and after the deinit (>)"
diff <(echo "$before") <(echo "$after") || true
