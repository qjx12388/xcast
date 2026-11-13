FROM node:22-bookworm-slim
WORKDIR /app/bridge
COPY bridge/package.json bridge/package-lock.json ./
ARG npm_config_registry
ARG npm_config_replace_registry_host
RUN npm ci --omit=dev --ignore-scripts && npm cache clean --force
COPY bridge/*.mjs ./
COPY bridge/icons/ ./icons/
COPY runtime/ /app/runtime/
COPY sdk/ /app/sdk/
ARG XCAST_EXTENSION=examples/docker-demo
COPY ${XCAST_EXTENSION}/ /app/extension/
RUN node /app/runtime/install-dependencies.mjs /app/extension
RUN mkdir /data && chown -R node:node /app /data
USER node
ENV XCAST_EXTENSION_DIR=/app/extension XCAST_EXTENSION_DATA_DIR=/data XCAST_RUNTIME_BIND=0.0.0.0 XCAST_RUNTIME_PORT=8790 NODE_ENV=production
EXPOSE 8790
CMD ["node", "/app/runtime/server.mjs"]
