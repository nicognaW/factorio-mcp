#!/bin/sh
set -e
BIN=/opt/factorio/bin/x64/factorio
SAVE=/factorio/saves/${SAVE_NAME}.zip
# Factorio writes config/user data next to the binary unless told otherwise
mkdir -p /opt/factorio/config
cat > /opt/factorio/config/config.ini <<CFG
[path]
read-data=__PATH__executable__/../../data
write-data=/factorio
CFG
if [ ! -f "$SAVE" ]; then
  echo "creating new map $SAVE"
  if [ -f /factorio/map-gen-settings.json ]; then
    $BIN --config /opt/factorio/config/config.ini --mod-directory /factorio/mods --create "$SAVE" --map-gen-settings /factorio/map-gen-settings.json
  else
    $BIN --config /opt/factorio/config/config.ini --mod-directory /factorio/mods --create "$SAVE"
  fi
fi
SETTINGS=""
[ -f /factorio/server-settings.json ] && SETTINGS="--server-settings /factorio/server-settings.json"
exec $BIN --config /opt/factorio/config/config.ini --mod-directory /factorio/mods $SETTINGS \
  --start-server "$SAVE" --rcon-port "$RCON_PORT" --rcon-password "$RCON_PASSWORD" "$@"
