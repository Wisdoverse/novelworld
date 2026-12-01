# ─── Build stage ────────────────────────────────────────────────────────────
FROM node:26-alpine@sha256:2d984a15c9b54fd0aeb608b8e0d0d83529eb34d2966db27a1fb4f1edc3d298a3 AS builder

ARG VITE_API_URL=/api
ENV VITE_API_URL=$VITE_API_URL

WORKDIR /app
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN npm install -g pnpm@11.24.0 && pnpm install --frozen-lockfile

COPY . .
RUN pnpm build

# ─── Runtime stage (Nginx static server) ────────────────────────────────────
FROM nginx:alpine@sha256:db35bfc6b2951e7f8a72db5db120288c127ffaeeb4a6d4b95a26fead017d5913 AS runtime

RUN apk add --no-cache --upgrade \
    curl=8.23.0-r0 libcurl=8.23.0-r0 libcrypto3=3.5.10-r0 libssl3=3.5.10-r0 \
    libuuid=2.42.3-r1 libexpat=2.11.0-r0 pcre2=10.49-r0 libx11=1.8.14-r0 \
    tiff=4.7.2-r0 musl-utils=1.2.6-r3 libxml2=2.13.9-r5 libxslt=1.1.43-r4

COPY --from=builder /app/dist /usr/share/nginx/html
COPY nginx-spa.conf /etc/nginx/conf.d/default.conf

EXPOSE 80
CMD ["nginx", "-g", "daemon off;"]
