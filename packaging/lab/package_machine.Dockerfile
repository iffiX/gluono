# A lab machine that installs Gluono from its packages: a fresh system of
# one distribution with curl and sudo, one user named `user` whom sudo lets
# in with no password, /srv/git for the push and clone, and no Gluono.
#
#   docker build -f package_machine.Dockerfile --build-arg BASE=<image> -t <tag> .
#
# Ubuntu and Fedora get no git: the deb and the rpm, or `gluono install`,
# bring it. Alpine has no package manager Gluono knows, so it gets git and
# git-lfs here, and coreutils for the lab's sha256sum -c --quiet.
ARG BASE
FROM ${BASE}
RUN set -e; \
    if command -v apt-get >/dev/null; then \
        apt-get update; \
        DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends curl ca-certificates sudo; \
        rm -rf /var/lib/apt/lists/*; \
        userdel -r ubuntu 2>/dev/null || true; \
        useradd -m -u 1000 -s /bin/bash user; \
    elif command -v dnf >/dev/null; then \
        dnf install -y sudo findutils; \
        dnf clean all; \
        useradd -m -u 1000 -s /bin/bash user; \
    else \
        apk add --no-cache curl sudo bash coreutils git git-lfs; \
        adduser -D -u 1000 -s /bin/bash user; \
    fi; \
    echo 'user ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/user; \
    chmod 440 /etc/sudoers.d/user; \
    mkdir -p /srv/git; \
    chown user /srv/git
USER user
WORKDIR /home/user
CMD ["sleep", "infinity"]
