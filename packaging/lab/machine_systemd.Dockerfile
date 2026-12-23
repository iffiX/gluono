# A lab machine that boots systemd: the machine of machine.Dockerfile, with
# systemd as its first process and a user manager for `user`, who lingers.
#
#   docker build -f machine_systemd.Dockerfile --build-arg BASE=<machine tag> -t <tag> .
#   docker run -d --privileged --cgroupns=private --tmpfs /run --tmpfs /run/lock <tag>
ARG BASE
FROM ${BASE}
USER root
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        systemd systemd-sysv dbus dbus-user-session \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /var/lib/systemd/linger \
    && touch /var/lib/systemd/linger/user
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
