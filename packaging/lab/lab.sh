#!/usr/bin/env bash
# The container lab: two machines and one MinIO on a network of their own.
#
#   lab.sh up    <NNN> <old|new>     build what is missing, start the lab
#   lab.sh down  <NNN> [old|new]     remove the lab's containers, network, volumes
#   lab.sh clean <NNN>               down, and remove the round's images
#   lab.sh exec  <NNN> <old|new> <m1|m2> <command...>
#
# NNN is the round number; every object is named glu<NNN>-<variant>-*, and
# carries the label gluono.lab=glu<NNN> so `down` finds it. The two variants
# of one round can run side by side.
#
# What `up` starts, for prefix P = glu<NNN>-<variant>:
#
#   P-net    a bridge network of the lab's own. Containers reach each other
#            by alias and reach the internet; nothing is published on the host.
#   P-minio  MinIO (alias `minio`, port 9000), root key gluono / 12345678,
#            one bucket `gluono`, reached path-style at minio:9000/gluono and
#            virtual-hosted at gluono.minio:9000.
#   P-sftp   an OpenSSH server (alias `sftp`, port 22): sftp.Dockerfile on
#            Debian trixie for `new`, on Ubuntu 22.04 for `old`. Its
#            accounts user, jailed and limited take the machines' keys.
#   P-m1     a machine (alias `m1`): machine.Dockerfile, user `user`, the
#   P-m2     client scripts read-only at /lab, and the volume P-repos at
#            /srv/git, which both machines share as the git remote
#            (file:///srv/git/<name>.git). Each has SSH keys of its own that
#            the sftp accounts take, ~/.ssh/id_ed25519 with no passphrase and
#            ~/.ssh/id_passphrase with the passphrase 123, a key they do not
#            take, ~/.ssh/id_other, and the sftp host's keys in known_hosts.
#
# $GLUONO_LAB_CPUSET, when set, is the CPUs every image's build and every
# container run on, as `--cpuset-cpus` takes them.
#
# A service under test runs inside a machine's network namespace, so it binds
# that machine's 127.0.0.1: `docker run --network container:P-m1 ...`, or a
# binary copied into the machine. A container added by hand carries a name
# starting with P- and the label, so `down` removes it too.
#
# The scripts under client/ run inside a machine as /lab/<script>, each one
# described in its own header: configure_git.sh writes Gluono's git lines,
# credential_helper.sh stands in for `gluono credential`, and push_repo.sh
# and clone_check.sh make, push, clone and compare a repository.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
LAB_KEY_ID="gluono"
LAB_KEY_SECRET="12345678"
BUCKET="gluono"
READY_TIMEOUT=60
DOWN_PASSES=3
CPUS=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || CPUS=(--cpuset-cpus "$GLUONO_LAB_CPUSET")

usage() {
    sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

check_round() {
    [[ "$1" =~ ^[0-9]{3}$ ]] || { echo "round number must be three digits: $1" >&2; exit 2; }
}

check_variant() {
    [[ "$1" == old || "$1" == new ]] || { echo "variant must be old or new: $1" >&2; exit 2; }
}

image_missing() {
    ! docker image inspect "$1" >/dev/null 2>&1
}

build_images() {
    local round="$1" variant="$2"
    if image_missing "glu${round}-machine:${variant}"; then
        echo "building glu${round}-machine:${variant}" >&2
        docker build -q "${CPUS[@]}" -f "$HERE/machine.Dockerfile" --build-arg "VARIANT=${variant}" \
            -t "glu${round}-machine:${variant}" "$HERE" >/dev/null
    fi
    local sftp_base=debian:trixie-slim
    [[ "$variant" == new ]] || sftp_base=ubuntu:22.04
    if image_missing "glu${round}-sftp:${variant}"; then
        echo "building glu${round}-sftp:${variant}" >&2
        docker build -q "${CPUS[@]}" -f "$HERE/sftp.Dockerfile" --build-arg "BASE=${sftp_base}" \
            -t "glu${round}-sftp:${variant}" "$HERE" >/dev/null
    fi
    if image_missing "glu${round}-minio:lab"; then
        echo "building glu${round}-minio:lab (MinIO from source, minutes on a cold cache)" >&2
        docker build -q "${CPUS[@]}" -f "$HERE/minio.Dockerfile" -t "glu${round}-minio:lab" "$HERE" >/dev/null
    fi
}

# Polls a command every 2 seconds until it succeeds or READY_TIMEOUT passes.
wait_for() {
    local what="$1"
    shift
    local deadline=$((SECONDS + READY_TIMEOUT))
    until "$@" >/dev/null 2>&1; do
        if ((SECONDS >= deadline)); then
            echo "$what: not ready after ${READY_TIMEOUT}s" >&2
            return 1
        fi
        sleep 2
    done
}

up() {
    local round="$1" variant="$2"
    local p="glu${round}-${variant}" label="gluono.lab=glu${round}"
    build_images "$round" "$variant"
    docker network create --label "$label" "$p-net" >/dev/null
    docker volume create --label "$label" "$p-repos" >/dev/null
    docker run -d "${CPUS[@]}" --name "$p-minio" --label "$label" --network "$p-net" \
        --network-alias minio --network-alias "$BUCKET.minio" -e MINIO_DOMAIN=minio \
        -e "MINIO_ROOT_USER=$LAB_KEY_ID" -e "MINIO_ROOT_PASSWORD=$LAB_KEY_SECRET" \
        "glu${round}-minio:lab" >/dev/null
    docker run -d "${CPUS[@]}" --name "$p-sftp" --label "$label" --network "$p-net" \
        --network-alias sftp "glu${round}-sftp:${variant}" >/dev/null
    local m
    for m in m1 m2; do
        docker run -d --init "${CPUS[@]}" --name "$p-$m" --hostname "$m" --label "$label" \
            --network "$p-net" --network-alias "$m" \
            -v "$HERE/client:/lab:ro" -v "$p-repos:/srv/git" \
            "glu${round}-machine:${variant}" >/dev/null
    done
    wait_for "sshd" docker exec "$p-m1" ssh-keyscan -T 2 sftp
    local account
    for m in m1 m2; do
        docker exec "$p-$m" sh -c 'mkdir -p -m 700 ~/.ssh && ssh-keygen -q -t ed25519 -N "" -f ~/.ssh/id_ed25519 \
            && ssh-keygen -q -t ed25519 -N 123 -f ~/.ssh/id_passphrase \
            && ssh-keygen -q -t ed25519 -N "" -f ~/.ssh/id_other \
            && ssh-keyscan -T 5 sftp > ~/.ssh/known_hosts 2>/dev/null'
        for account in user jailed limited; do
            docker exec "$p-$m" cat /home/user/.ssh/id_ed25519.pub /home/user/.ssh/id_passphrase.pub |
                docker exec -i "$p-sftp" sh -c "cat >> /home/$account/.ssh/authorized_keys"
        done
    done
    wait_for "MinIO" docker exec "$p-minio" curl -fsS http://127.0.0.1:9000/minio/health/ready
    docker exec "$p-minio" curl -fsS -X PUT \
        --aws-sigv4 "aws:amz:us-east-1:s3" --user "$LAB_KEY_ID:$LAB_KEY_SECRET" \
        -H "x-amz-content-sha256: UNSIGNED-PAYLOAD" \
        "http://127.0.0.1:9000/$BUCKET" >/dev/null
    echo "$p: m1, m2, minio and sftp up, bucket $BUCKET"
}

# Prints the lab's containers, networks and volumes of a round and variant.
lab_objects() {
    local filter="label=gluono.lab=glu${1}" name="name=glu${1}-${2}"
    docker ps -aq --filter "$filter" --filter "$name"
    docker network ls -q --filter "$filter" --filter "$name"
    docker volume ls -q --filter "$filter" --filter "$name"
}

# Removes the lab's containers, then its networks and volumes. A removal
# that fails leaves the rest to the next of DOWN_PASSES passes, and the last
# pass names what is left.
down() {
    local round="$1" variant="${2:-}"
    local filter="label=gluono.lab=glu${round}" name="name=glu${round}-${variant}"
    local pass object
    for ((pass = 1; pass <= DOWN_PASSES; pass++)); do
        for object in $(docker ps -aq --filter "$filter" --filter "$name"); do
            docker rm -f "$object" >/dev/null || true
        done
        for object in $(docker network ls -q --filter "$filter" --filter "$name"); do
            docker network rm "$object" >/dev/null || true
        done
        for object in $(docker volume ls -q --filter "$filter" --filter "$name"); do
            docker volume rm "$object" >/dev/null || true
        done
        [[ -n "$(lab_objects "$round" "$variant")" ]] || break
        sleep 2
    done
    if [[ -n "$(lab_objects "$round" "$variant")" ]]; then
        echo "glu${round}-${variant:-*}: left after $DOWN_PASSES passes:" $(lab_objects "$round" "$variant") >&2
        return 1
    fi
    echo "glu${round}-${variant:-*}: down"
}

clean() {
    local round="$1"
    down "$round"
    local image
    for image in $(docker images --format '{{.Repository}}:{{.Tag}}' | grep "^glu${round}-" || true); do
        docker rmi "$image" >/dev/null
    done
    echo "glu${round}: images removed"
}

[[ $# -ge 2 ]] || usage
action="$1"
round="$2"
check_round "$round"
case "$action" in
    up)
        [[ $# -eq 3 ]] || usage
        check_variant "$3"
        up "$round" "$3"
        ;;
    down)
        [[ $# -le 3 ]] || usage
        [[ $# -lt 3 ]] || check_variant "$3"
        down "$round" "${3:-}"
        ;;
    clean)
        clean "$round"
        ;;
    exec)
        [[ $# -ge 5 ]] || usage
        check_variant "$3"
        [[ "$4" == m1 || "$4" == m2 ]] || usage
        container="glu${round}-$3-$4"
        shift 4
        exec docker exec -i "$container" "$@"
        ;;
    *)
        usage
        ;;
esac
