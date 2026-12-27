# The server, and what makes its backups. Built from the root of the repository,
# because the server needs two crates of the application:
#
#   docker build -f backend/Dockerfile --target server -t inupm-live-server .
#
# Every image is named by its version and pinned by its digest, for arm64 and
# amd64 alike. deploy/compose.yml names postgres and must name the same one.

FROM rust:1.100-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS build
ARG TARGETARCH
# More makes it faster where there is more memory than on a small VPS: each job
# takes up to 1.5 GB.
ARG JOBS=1
# One unit, as in Cargo.toml, takes 2.4 GB.
ENV CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
WORKDIR /build
COPY client-desktop/Cargo.toml client-desktop/
COPY client-desktop/crates/protocol client-desktop/crates/protocol
COPY client-desktop/crates/domain client-desktop/crates/domain
COPY backend/Cargo.toml backend/Cargo.lock backend/
COPY backend/migrations backend/migrations
COPY backend/src backend/src
# The crates stay compiled between two builds. Our own files are touched, because
# cargo compares times, and a file can be older than the last build and still new.
RUN --mount=type=cache,id=inupm-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=inupm-target-$TARGETARCH,target=/build/backend/target \
    find backend/src backend/migrations client-desktop -type f -exec touch {} + \
    && cargo build --manifest-path backend/Cargo.toml --release --locked --jobs $JOBS \
    && cp backend/target/release/inupm-server /inupm-server


FROM restic/restic:0.20.0@sha256:c907f4b76cf63e41517573a37b0319ff78b83db524aac3401a1cf54521d8f2a4 AS restic


# Has pg_dump of the version of the database, and bash.
FROM postgres:18.7@sha256:5bf055c7e002b432aea71501b03b09c53097f68e4456a87529efb48637fae579 AS backup
COPY --from=restic /usr/bin/restic /usr/local/bin/
COPY --from=restic /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
# ssh is only for a place reached by SFTP. It comes with a C library of its own,
# and with two more that nothing else here may find.
COPY --from=restic /usr/bin/ssh /usr/local/bin/
COPY --from=restic /lib/ld-musl-*.so.1 /usr/lib/
COPY --from=restic /usr/lib/libcrypto.so.3 /usr/lib/libz.so.1 /opt/ssh/
RUN echo /opt/ssh | tee /etc/ld-musl-aarch64.path > /etc/ld-musl-x86_64.path
COPY --from=build /inupm-server /usr/local/bin/
COPY --chmod=755 backend/deploy/backup.sh /usr/local/bin/backup
# The user of the server, who alone may read the files.
RUN useradd --uid 10001 --user-group --no-create-home --home-dir /backup inupm \
    && install -d -o inupm -g inupm -m 700 /backup /files
USER inupm
ENTRYPOINT ["backup"]
CMD ["daily"]


FROM debian:13.8-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS server
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* /var/log/* \
    && useradd --uid 10001 --user-group --no-create-home --shell /usr/sbin/nologin inupm \
    && install -d -o inupm -g inupm -m 700 /files
COPY --from=build /inupm-server /usr/local/bin/
USER inupm
ENV INUPM_LISTEN=0.0.0.0:8787 INUPM_FILES=/files/now
EXPOSE 8787
ENTRYPOINT ["inupm-server"]
