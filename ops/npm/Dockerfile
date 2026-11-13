FROM node:22-bookworm-slim
WORKDIR /opt/verdaccio
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts && mkdir -p /verdaccio/storage && chown node:node /verdaccio/storage
USER node
EXPOSE 4873
CMD ["node", "node_modules/verdaccio/bin/verdaccio", "--config", "/verdaccio/conf/config.yaml"]
