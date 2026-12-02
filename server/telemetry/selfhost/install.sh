#!/usr/bin/env bash
# Install / update the statistics server on a Linux server (run as root, from the folder that holds
# worker.js, schema.sql, package.json and selfhost/):
#
#   bash selfhost/install.sh <public IP or domain> [port]
#
# Creates on first run: the service user, /opt/xxtplus-telemetry, /var/lib/xxtplus-telemetry,
# /etc/xxtplus-telemetry/{env,cert.pem,key.pem} (a self-signed certificate for the address, 10 years,
# and a random 32-character admin password, printed once). Later runs only update the program.
set -euo pipefail

ADDRESS="${1:?usage: install.sh <public IP or domain> [port]}"
PORT="${2:-8443}"
NODE_VERSION="v22.21.1"                      # node:sqlite without a flag needs 22.13+
APP=/opt/xxtplus-telemetry
DATA=/var/lib/xxtplus-telemetry
CONF=/etc/xxtplus-telemetry
SRC="$(cd "$(dirname "$0")/.." && pwd)"

# ---- Node.js (official build, from the npmmirror copy: reachable from mainland China)
node_ok() {
  [ -x /opt/node/bin/node ] && /opt/node/bin/node -e '
    const [a, b] = process.versions.node.split(".").map(Number);
    process.exit(a > 22 || (a === 22 && b >= 13) ? 0 : 1)' 2>/dev/null
}
if ! node_ok; then
  case "$(uname -m)" in
    x86_64) ARCH=x64 ;;
    aarch64) ARCH=arm64 ;;
    *) echo "unsupported CPU: $(uname -m)"; exit 1 ;;
  esac
  TARBALL="node-${NODE_VERSION}-linux-${ARCH}.tar.xz"
  TMP="$(mktemp -d)"
  curl -fsSL "https://npmmirror.com/mirrors/node/${NODE_VERSION}/${TARBALL}" -o "$TMP/$TARBALL"
  curl -fsSL "https://npmmirror.com/mirrors/node/${NODE_VERSION}/SHASUMS256.txt" -o "$TMP/SHASUMS256.txt"
  (cd "$TMP" && grep " ${TARBALL}\$" SHASUMS256.txt | sha256sum -c -)
  rm -rf /opt/node && mkdir -p /opt/node
  tar -xJf "$TMP/$TARBALL" -C /opt/node --strip-components=1
  rm -rf "$TMP"
fi
echo "node: $(/opt/node/bin/node -v)"

# ---- user and folders
id xxtplus >/dev/null 2>&1 || useradd --system --no-create-home --shell /sbin/nologin xxtplus
mkdir -p "$APP/selfhost" "$DATA" "$CONF"
install -m 644 "$SRC/worker.js" "$SRC/schema.sql" "$SRC/package.json" "$APP/"
install -m 644 "$SRC/selfhost/server.js" "$SRC/selfhost/d1.js" "$APP/selfhost/"
chown -R xxtplus:xxtplus "$DATA"
chmod 750 "$DATA"

# ---- certificate (self-signed, for this address) — kept on updates
if [ ! -f "$CONF/cert.pem" ]; then
  if [[ "$ADDRESS" =~ ^[0-9.]+$ ]]; then SAN="IP:$ADDRESS"; else SAN="DNS:$ADDRESS"; fi
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 3650 \
    -subj "/CN=xxtplus-telemetry" -addext "subjectAltName=$SAN" \
    -keyout "$CONF/key.pem" -out "$CONF/cert.pem" 2>/dev/null
fi

# ---- settings and the admin password — kept on updates
if [ ! -f "$CONF/env" ]; then
  TOKEN="$(openssl rand -base64 48 | tr -dc 'A-Za-z0-9' | head -c 32)"
  printf 'ADMIN_TOKEN=%s\nPORT=%s\nRETENTION_DAYS=90\n' "$TOKEN" "$PORT" > "$CONF/env"
  echo "=============================================================="
  echo " 管理密码（只显示这一次，请保存）：$TOKEN"
  echo "=============================================================="
fi
chown root:xxtplus "$CONF" "$CONF/env" "$CONF/key.pem" "$CONF/cert.pem"
chmod 750 "$CONF"
chmod 640 "$CONF/env" "$CONF/key.pem"
chmod 644 "$CONF/cert.pem"

# ---- service
install -m 644 "$SRC/selfhost/xxtplus-telemetry.service" /etc/systemd/system/xxtplus-telemetry.service
systemctl daemon-reload
systemctl enable xxtplus-telemetry >/dev/null 2>&1
systemctl restart xxtplus-telemetry

# ---- the server's own firewall, when one is running (the cloud security group is separate)
if systemctl is-active --quiet firewalld; then
  firewall-cmd --quiet --permanent --add-port="${PORT}/tcp" && firewall-cmd --quiet --reload
elif command -v ufw >/dev/null 2>&1 && ufw status | grep -q "Status: active"; then
  ufw allow "${PORT}/tcp" >/dev/null
fi

sleep 2
systemctl --no-pager --lines=5 status xxtplus-telemetry | head -12
echo "certificate SHA-256: $(openssl x509 -in "$CONF/cert.pem" -noout -fingerprint -sha256 | cut -d= -f2)"
