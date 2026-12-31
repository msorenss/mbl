#!/bin/sh
# Installs MBL's storage node on Raspberry Pi OS (64-bit), Debian or Ubuntu:
#   curl -fsSL https://msorenss.github.io/mbl/apt/node.sh | sudo sh
# It adds MBL's signed package repository, so later versions arrive with the system's updates.
set -eu

main() {
    site=https://msorenss.github.io/mbl/apt
    if [ "$(id -u)" -ne 0 ]; then
        echo "Run this as root: put sudo before sh." >&2
        exit 1
    fi
    if ! command -v apt-get >/dev/null 2>&1; then
        echo "This works on Raspberry Pi OS, Debian and Ubuntu. For other systems, see" >&2
        echo "https://msorenss.github.io/mbl/handbook/distributed-workers.html" >&2
        exit 1
    fi
    case "$(dpkg --print-architecture)" in
        arm64 | amd64) ;;
        *)
            echo "MBL needs a 64-bit system (arm64 or amd64)." >&2
            exit 1
            ;;
    esac
    install -d -m 0755 /usr/share/keyrings
    curl -fsSL "$site/mbl-archive-keyring.gpg" -o /usr/share/keyrings/mbl-archive-keyring.gpg
    curl -fsSL "$site/mbl.list" -o /etc/apt/sources.list.d/mbl.list
    chmod 0644 /usr/share/keyrings/mbl-archive-keyring.gpg /etc/apt/sources.list.d/mbl.list
    apt-get update
    apt-get install -y mbl-node
}

# Last, so that a download that breaks off does nothing.
main
