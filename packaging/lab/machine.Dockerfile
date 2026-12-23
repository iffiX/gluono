# A lab "machine": an ordinary person's Linux with git, git-lfs, curl and an
# SSH client, one user named `user` whom sudo lets in with no password, and
# no Gluono.
#
#   docker build -f machine.Dockerfile --build-arg VARIANT=old -t <tag> .
#
# VARIANT=old  Ubuntu 22.04 with its own packages (git 2.34, git-lfs 3.0.2):
#              the oldest pair a supported system ships.
# VARIANT=new  Ubuntu 26.04, git from the git-core PPA, and git-lfs from its
#              GitHub release, checked against the release's sha256 list.
ARG VARIANT=old

FROM ubuntu:22.04 AS old
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        git git-lfs curl ca-certificates openssh-client sudo \
    && rm -rf /var/lib/apt/lists/*

FROM ubuntu:26.04 AS new
ARG GIT_LFS_VERSION=3.8.1
# The git-core PPA's signing key (rsa4096, 2024), by its full fingerprint.
ARG GIT_CORE_FINGERPRINT=F911AB184317630C59970973E363C90F8F1B6217
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        curl ca-certificates \
    && mkdir -p /etc/apt/keyrings \
    && curl -fsSL "https://keyserver.ubuntu.com/pks/lookup?op=get&search=0x${GIT_CORE_FINGERPRINT}" \
        -o /etc/apt/keyrings/git-core.asc \
    && printf '%s\n' \
        'Types: deb' \
        'URIs: https://ppa.launchpadcontent.net/git-core/ppa/ubuntu' \
        "Suites: $(. /etc/os-release && echo "$VERSION_CODENAME")" \
        'Components: main' \
        'Signed-By: /etc/apt/keyrings/git-core.asc' \
        > /etc/apt/sources.list.d/git-core.sources \
    && apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        git openssh-client sudo \
    && rm -rf /var/lib/apt/lists/*
RUN set -e; \
    arch="$(dpkg --print-architecture)"; \
    name="git-lfs-linux-${arch}-v${GIT_LFS_VERSION}.tar.gz"; \
    base="https://github.com/git-lfs/git-lfs/releases/download/v${GIT_LFS_VERSION}"; \
    cd /tmp; \
    curl -fsSLO "${base}/${name}"; \
    curl -fsSL "${base}/sha256sums.asc" | grep " \*${name}\$" | sha256sum -c -; \
    tar -xzf "${name}"; \
    install -m 755 "git-lfs-${GIT_LFS_VERSION}/git-lfs" /usr/bin/git-lfs; \
    rm -rf /tmp/*

FROM ${VARIANT}
# /srv/git holds the lab's bare repositories, a volume both machines mount; a
# new volume takes this directory's owner.
RUN userdel -r ubuntu 2>/dev/null; useradd -m -u 1000 -s /bin/bash user \
    && echo 'user ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/user && chmod 440 /etc/sudoers.d/user \
    && mkdir -p /srv/git && chown user:user /srv/git
USER user
WORKDIR /home/user
CMD ["sleep", "infinity"]
