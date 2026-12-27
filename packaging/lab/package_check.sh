#!/usr/bin/env bash
# The packages of a release on fresh Linux systems in containers, through
# install.sh and packaging/ci/install_check.sh: a package with a changed byte
# refused, an install, a push and a clone through the installed gluono, an
# upgrade over itself, an uninstall, and the files left behind. A second
# account, `second`, runs its own service, and its window on a desktop,
# during each upgrade and the uninstall (install_check.sh --second).
#
#   package_check.sh <NNN> <system> <release directory> [<other build directory>]
#
# The other build is a release directory of the same version built from
# another commit: it is installed first, and the release's packages over it
# (install_check.sh --other).
#
# The systems, each with the package install.sh picks there:
#
#   ubuntu2204-deb       Ubuntu 22.04 with a desktop: the deb
#   ubuntu2604-deb       Ubuntu 26.04 with a desktop: the deb
#   debian12-deb         Debian 12 with a desktop: the deb
#   fedora-rpm           Fedora 45 with a desktop: the rpm
#   ubuntu2204-deb-systemd  Ubuntu 22.04 with a desktop, booted with systemd
#                        and a user manager for each account: the deb
#   fedora-rpm-systemd   Fedora 45 with a desktop, booted the same: the rpm
#   ubuntu2204-tar       Ubuntu 22.04 with no desktop: the headless tar
#   ubuntu2204-systemd   the same, booted with systemd and a user manager
#   alpine-tar           Alpine 3.25: the headless tar
#
# A desktop is the variable XDG_CURRENT_DESKTOP and the display :99 of
# Xvfb, on which the check starts the window before the uninstall. The image is
# glu<NNN>-package:<system> (package_machine.Dockerfile, and
# machine_systemd.Dockerfile over it for the systemd systems), built when
# missing; the container glu<NNN>-package-<system> runs as `user`, and is
# removed when the check ends. Only the systemd systems have a service
# manager, and only there does an upgrade start an account's service and
# window again. On the others `gluono init` starts the service as a process
# of its own: the check waits for it after each install, and finds no
# `gluono serve` of `user` after the uninstall. $GLUONO_LAB_CPUSET, when
# set, is the CPUs the image's build and the container run on.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"

usage() {
    sed -n '2,38p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ ($# -eq 3 || ($# -eq 4 && -f "$4/SHA256SUMS")) && "$1" =~ ^[0-9]{3}$ && -f "$3/SHA256SUMS" ]] || usage
round="$1"
system="$2"
release="$(cd "$3" && pwd)"
other=()
[[ $# -eq 3 ]] || other=(--other /other)
desktop=(-e XDG_CURRENT_DESKTOP=lab -e DISPLAY=:99)
case "$system" in
    ubuntu2204-deb | ubuntu2204-deb-systemd) base=ubuntu:22.04 ;;
    ubuntu2604-deb) base=ubuntu:26.04 ;;
    debian12-deb) base=debian:12 ;;
    fedora-rpm | fedora-rpm-systemd) base=fedora:45 ;;
    ubuntu2204-tar | ubuntu2204-systemd) base=ubuntu:22.04 desktop=() ;;
    alpine-tar) base=alpine:3.25 desktop=() ;;
    *) usage ;;
esac
image="glu${round}-package:$system"
cpus=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_LAB_CPUSET")
container="glu${round}-package-$system"

build_image() {
    local tag="$1"
    shift
    if ! docker image inspect "$tag" >/dev/null 2>&1; then
        echo "building $tag" >&2
        docker build -q "${cpus[@]}" "$@" -t "$tag" "$HERE" >/dev/null
    fi
}

mounts=(-v "$release:/release:ro" -v "$HERE/client:/lab:ro"
    -v "$CHECKOUT/packaging/ci/install_check.sh:/check/install_check.sh:ro")
[[ $# -eq 3 ]] || mounts+=(-v "$(cd "$4" && pwd):/other:ro")
user_session=()
docker rm -f "$container" >/dev/null 2>&1 || true
trap 'docker rm -f "$container" >/dev/null 2>&1 || true' EXIT
if [[ "$system" == *-systemd ]]; then
    under="${system%-systemd}"
    [[ "$under" == *-deb || "$under" == *-rpm ]] || under=ubuntu2204-tar
    build_image "glu${round}-package:$under" -f "$HERE/package_machine.Dockerfile" \
        --build-arg "BASE=$base" ${desktop[@]+--build-arg DESKTOP=1}
    build_image "$image" -f "$HERE/machine_systemd.Dockerfile" \
        --build-arg "BASE=glu${round}-package:$under"
    docker run -d "${cpus[@]}" --name "$container" --label "gluono.lab=glu${round}" \
        --privileged --cgroupns=private --tmpfs /run --tmpfs /run/lock "${mounts[@]}" \
        "$image" >/dev/null
    user_session=(-u user -e XDG_RUNTIME_DIR=/run/user/1000)
    deadline=$((SECONDS + 60))
    until docker exec "${user_session[@]}" "$container" systemctl --user is-system-running \
        >/dev/null 2>&1; do
        ((SECONDS < deadline)) || { echo "no user manager after 60 s" >&2; exit 1; }
        sleep 2
    done
    docker exec "$container" loginctl enable-linger second
    until docker exec -u second -e XDG_RUNTIME_DIR=/run/user/1001 "$container" \
        systemctl --user is-system-running >/dev/null 2>&1; do
        ((SECONDS < deadline)) || { echo "no user manager of second after 60 s" >&2; exit 1; }
        sleep 2
    done
    if [[ ${#desktop[@]} -gt 0 ]]; then
        docker exec -d -u user "$container" Xvfb :99 -ac -screen 0 1280x1024x24
    fi
else
    build_image "$image" -f "$HERE/package_machine.Dockerfile" --build-arg "BASE=$base" \
        ${desktop[@]+--build-arg DESKTOP=1}
    # Root reads another account's /proc/<pid>/exe with CAP_SYS_PTRACE, which
    # a machine's root has and Docker's drops.
    docker run -d --init --cap-add SYS_PTRACE "${cpus[@]}" --name "$container" --label "gluono.lab=glu${round}" \
        "${mounts[@]}" "$image" >/dev/null
    if [[ ${#desktop[@]} -gt 0 ]]; then
        docker exec -d -u user "$container" Xvfb :99 -ac -screen 0 1280x1024x24
    fi
fi
echo "== $system: $(docker exec "$container" sh -c '. /etc/os-release && echo "$PRETTY_NAME"')"
docker exec ${user_session[@]+"${user_session[@]}"} ${desktop[@]+"${desktop[@]}"} -e PATH=/home/user/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    "$container" bash /check/install_check.sh /release ${other[@]+"${other[@]}"} --second second --push-clone
