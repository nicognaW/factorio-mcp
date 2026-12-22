# Dev/test Factorio headless server for factorio-mcp.
# Build context = repo root (needs vendor/factorio-headless.tar.xz, see dev/README).
FROM --platform=linux/amd64 debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates xz-utils && rm -rf /var/lib/apt/lists/*
ADD vendor/factorio-headless.tar.xz /opt/
COPY dev/entrypoint.sh /entrypoint.sh
RUN chmod +x /entrypoint.sh && mkdir -p /factorio/saves /factorio/mods /factorio/script-output
ENV RCON_PORT=27015 RCON_PASSWORD=factorio-mcp-dev SAVE_NAME=mcp-test
EXPOSE 27015/tcp 34197/udp
ENTRYPOINT ["/entrypoint.sh"]
