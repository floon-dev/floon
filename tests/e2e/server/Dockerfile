FROM ubuntu:26.04
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends systemd systemd-sysv dbus-user-session libpam-systemd polkitd openssh-server git >/dev/null \
 && useradd -m -s /bin/bash me && mkdir -p /home/me/.ssh /home/me/work && ssh-keygen -A && systemctl enable ssh
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
