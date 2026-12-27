# A lab machine that installs Gluono from its packages: a fresh system of
# one distribution with curl and sudo, one user named `user` whom sudo lets
# in with no password, a second account `second`, /srv/git for the push and
# clone, and no Gluono. With DESKTOP=1 it also has Xvfb, the display the
# window is started on, and the tools that read whether a window is shown.
#
#   docker build -f package_machine.Dockerfile --build-arg BASE=<image> [--build-arg DESKTOP=1] -t <tag> .
#
# Ubuntu and Fedora get no git: the deb and the rpm, or `gluono init`,
# bring it. Alpine has no package manager Gluono knows, so it gets git and
# git-lfs here, and coreutils for the lab's sha256sum -c --quiet. A Debian
# or Ubuntu with DESKTOP=1 gets no ca-certificates, which the deb brings;
# Fedora's dnf needs it, so the Fedora image keeps the one of its base.
ARG BASE
FROM ${BASE}
ARG DESKTOP
RUN set -e; \
    if command -v apt-get >/dev/null; then \
        apt-get update; \
        extra=ca-certificates; \
        [ -z "$DESKTOP" ] || extra="xvfb xdotool x11-utils"; \
        DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends curl sudo $extra; \
        rm -rf /var/lib/apt/lists/*; \
        userdel -r ubuntu 2>/dev/null || true; \
        useradd -m -u 1000 -s /bin/bash user; \
        useradd -m -u 1001 -s /bin/bash second; \
    elif command -v dnf >/dev/null; then \
        dnf install -y sudo findutils procps-ng ${DESKTOP:+xorg-x11-server-Xvfb xdotool xwininfo}; \
        dnf clean all; \
        useradd -m -u 1000 -s /bin/bash user; \
        useradd -m -u 1001 -s /bin/bash second; \
    else \
        apk add --no-cache curl sudo bash coreutils git git-lfs; \
        adduser -D -u 1000 -s /bin/bash user; \
        adduser -D -u 1001 -s /bin/bash second; \
    fi; \
    echo 'user ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/user; \
    chmod 440 /etc/sudoers.d/user; \
    mkdir -p /srv/git; \
    chown user /srv/git
USER user
WORKDIR /home/user
CMD ["sleep", "infinity"]
