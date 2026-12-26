# The lab's SFTP storage: OpenSSH's server with password and key
# authentication.
#
#   docker build -f sftp.Dockerfile [--build-arg BASE=ubuntu:22.04] -t <tag> .
#
# Three accounts, each with the password 123 and the authorized keys
# lab.sh copies in:
#
#   user     a shell account; its storage is /srv/gluono
#   jailed   SFTP alone, in a chroot of /srv/jail/jailed; its storage is /data
#   limited  SFTP alone, with posix-rename@openssh.com, copy-data and
#            fsync@openssh.com refused; its storage is /srv/limited
#
# /srv/readonly, and the chroot's top for jailed, is a directory no account
# writes in.
#
# BASE=debian:trixie-slim has OpenSSH 10 with copy-data. BASE=ubuntu:22.04
# has OpenSSH 8.9, which offers no copy-data. On OpenSSH 9.8 and later the
# server's penalties are off: the suites fail to sign in on purpose many
# times from one address, and a penalized address is refused every connection. iproute2 lets a test add delay
# with tc when the container runs with NET_ADMIN.
ARG BASE=debian:trixie-slim
FROM ${BASE}
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        openssh-server iproute2 \
    && rm -rf /var/lib/apt/lists/*
RUN useradd -m -u 1000 -s /bin/bash user \
    && useradd -m -u 1001 -s /usr/sbin/nologin jailed \
    && useradd -m -u 1002 -s /usr/sbin/nologin limited \
    && mkdir -p /srv/gluono /srv/jail/jailed/data /srv/limited /srv/readonly /run/sshd \
    && chown user:user /srv/gluono \
    && chown jailed:jailed /srv/jail/jailed/data \
    && chown limited:limited /srv/limited \
    && for account in user jailed limited; do \
        install -d -m 700 -o "$account" -g "$account" "/home/$account/.ssh"; \
        install -m 600 -o "$account" -g "$account" /dev/null "/home/$account/.ssh/authorized_keys"; \
        echo "$account:123" | chpasswd; \
    done \
    && sed -i 's/^Subsystem/#Subsystem/' /etc/ssh/sshd_config \
    && printf '%s\n' \
        'PasswordAuthentication yes' \
        'KbdInteractiveAuthentication no' \
        'PubkeyAuthentication yes' \
        'Subsystem sftp internal-sftp' \
        'Match User jailed' \
        '    ChrootDirectory /srv/jail/%u' \
        '    ForceCommand internal-sftp' \
        '    AllowTcpForwarding no' \
        'Match User limited' \
        '    ForceCommand internal-sftp -P posix-rename@openssh.com,copy-data,fsync@openssh.com' \
        '    AllowTcpForwarding no' \
        >> /etc/ssh/sshd_config \
    && ssh-keygen -A \
    && if /usr/sbin/sshd -t -o PerSourcePenalties=no 2>/dev/null; then \
        sed -i '1i PerSourcePenalties no' /etc/ssh/sshd_config; \
    fi
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e"]
