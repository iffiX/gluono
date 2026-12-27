# A lab machine that boots systemd: the machine of machine.Dockerfile or
# package_machine.Dockerfile, Debian's, Ubuntu's or Fedora's, with systemd as
# its first process and a user manager for `user`, who lingers, and tc,
# which slows a transfer down.
#
#   docker build -f machine_systemd.Dockerfile --build-arg BASE=<machine tag> -t <tag> .
#   docker run -d --privileged --cgroupns=private --tmpfs /run --tmpfs /run/lock <tag>
ARG BASE
FROM ${BASE}
USER root
RUN if command -v apt-get >/dev/null; then \
        apt-get update \
        && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
            systemd systemd-sysv dbus dbus-user-session iproute2 \
        && rm -rf /var/lib/apt/lists/*; \
    else \
        dnf install -y systemd dbus-daemon iproute iproute-tc && dnf clean all; \
    fi \
    && mkdir -p /var/lib/systemd/linger \
    && touch /var/lib/systemd/linger/user
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
