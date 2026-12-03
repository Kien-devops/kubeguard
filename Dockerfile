# Stage 1: Build embedded React/Tailwind Web UI
FROM node:22-alpine AS web-builder
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# Stage 2: Build static/stripped Rust binary with rust-embed
FROM rust:bookworm AS rust-builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY --from=web-builder /app/web/dist ./web/dist
RUN cargo build --release --bin kubeguard && strip target/release/kubeguard

# Stage 3: Minimal distroless runtime (non-root)
FROM gcr.io/distroless/cc-debian12:nonroot
WORKDIR /
COPY --from=rust-builder /app/target/release/kubeguard /kubeguard
ENV KUBEGUARD_ADDR=0.0.0.0:8080
ENV KUBEGUARD_NAMESPACE=kubeguard-system
ENV RUST_LOG=info
EXPOSE 8080
USER nonroot:nonroot
ENTRYPOINT ["/kubeguard"]
