# The control plane, as a thing a stranger can run.
#
# One image, one port. The interface is compiled into the binary rather than
# served beside it, so there is no Node process here, no second container to
# version in step, and no reverse proxy needed to make two origins look like
# one. See crates/ft-server/src/web.rs.
#
# **It runs no agents.** It used to: the control plane could spawn a worker as
# a child of its own process, which put an agent in here as the same user, with
# this container's filesystem, its environment, and the database credentials,
# root key and updater token in it. That is gone, and so are the packages it
# needed — git, tmux and Node. Agents run on machines added over ssh.
#
# What is left is what the control plane itself shells out to: `ssh` to reach a
# machine (transport.rs), `sh` through it, `ssh-keygen` for its own key pair
# (sshkey.rs), and `curl` at build time for the worker tarballs below.

# The interface first, because the Rust build embeds its output: the
# application, served at the root address. A binary built without it serves
# nothing and says so, so this stage is not optional — see
# crates/ft-server/src/web.rs.
#
# Pinned to the machine doing the building: it produces JavaScript, which is
# the same bytes whatever it was built on, and emulating it under QEMU for a
# foreign architecture would cost minutes for nothing.
FROM --platform=$BUILDPLATFORM node:22-bookworm-slim AS renderer
WORKDIR /desktop

# pnpm's version comes from the `packageManager` field in
# `desktop/package.json`, copied in below before anything runs pnpm: corepack
# reads it from the working directory. One pin, in the file every other way of
# installing this tree reads too, rather than a second one here to drift from
# it. Without the field corepack would activate whatever its own default
# happens to be on this base image.
RUN corepack enable

# The lockfile alone first, so changing a component does not re-install
# everything.
COPY desktop/package.json desktop/pnpm-lock.yaml desktop/pnpm-workspace.yaml ./
RUN --mount=type=cache,target=/root/.local/share/pnpm/store,sharing=locked \
    pnpm install --frozen-lockfile

# Only what Vite reads. The Tauri shell is a sibling of these and is not built
# here — this image has no native window to put it in, and its Rust crate would
# pull a second toolchain into a stage that exists to produce JavaScript.
COPY desktop/index.html desktop/vite.config.ts desktop/tsconfig*.json ./
COPY desktop/src ./src
COPY desktop/public ./public
RUN pnpm build

# Cross-compiled, not emulated — the same arrangement as Dockerfile.worker, and
# for the same reason: an arm64 image should be compiled at full speed on an
# amd64 runner.
FROM --platform=$BUILDPLATFORM rust:1-bookworm AS build
WORKDIR /src

ARG BUILDARCH
ARG TARGETARCH

RUN if [ "$BUILDARCH" != "$TARGETARCH" ]; then \
        apt-get update && case "$TARGETARCH" in \
            amd64) apt-get install -y --no-install-recommends \
                       gcc-x86-64-linux-gnu libc6-dev-amd64-cross ;; \
            arm64) apt-get install -y --no-install-recommends \
                       gcc-aarch64-linux-gnu libc6-dev-arm64-cross ;; \
            *) echo "no cross toolchain known for $TARGETARCH" >&2; exit 1 ;; \
        esac && rm -rf /var/lib/apt/lists/*; \
    fi

RUN case "$TARGETARCH" in \
        amd64) echo x86_64-unknown-linux-gnu  > /target ;; \
        arm64) echo aarch64-unknown-linux-gnu > /target ;; \
        *) echo "no Rust target known for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$(cat /target)"

ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
ENV CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
# Embedded in the control plane: the worker installer it runs over ssh.
COPY install ./install

# Where the first stage left the interface. rust-embed reads it at compile
# time, so it has to be in place before cargo runs rather than copied in after.
COPY --from=renderer /desktop/dist ./desktop/dist

RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    # Only this binary. The package also builds `firetower-worker`, which
    # belongs on a machine rather than in here: nothing in this image runs a
    # worker.
    cargo build --release -p ft-cli --bin firetower --target "$(cat /target)" \
    && cp "target/$(cat /target)/release/firetower" /firetower

FROM debian:bookworm-slim

# openssh-client because a machine is reached by ssh-ing to it,
# ca-certificates because that and everything else is over TLS, and curl for
# the worker tarballs fetched below.
#
# **No git, no tmux, no Node.** They were here because an agent could run in
# this container: git to clone, tmux so it outlived the connection that started
# it, Node to fetch and run it. They are what a *machine* needs, which is why
# `host_readiness` asks a machine for them, and nothing in this image shells
# out to any of the three. (`vault.rs`'s `GIT` is the name of a credential
# scope, not a binary.)
RUN apt-get update && apt-get install -y --no-install-recommends \
        openssh-client ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /firetower /usr/local/bin/firetower

# The worker this control plane installs onto machines: the tarballs released
# with this version, for every shape a machine can be. Streamed down the ssh
# connection by "Install the worker", so a machine never has to reach GitHub
# and the worker a control plane installs is the one it was released with.
#
# Best effort per shape, and **not** best effort for the whole set. A
# development build has no release to fetch from and must still build; a
# released version with nothing at all in this directory is a control plane
# that cannot install a worker onto any machine, and it has to say so here
# rather than once per customer.
#
# It used to be best effort throughout: four `curl` failures, four lines in
# the build log, and an image that looked exactly like a good one. That is
# how the image for 0.95.2 was hand-dispatched against a release carrying no
# worker assets — `release.yml`'s `worker-release` had been skipped for days
# — and `cloud.usefiretower.com` ran for four of them with an empty
# directory here and no way to say so.
#
# `released` asks one positive question — is `VERSION` plain dotted digits —
# so `0.95.2` is a release and `edge` and `0.0.0-dev` are not. The other way
# round is a list of the values that are not releases, which is a list
# anybody can add to without noticing this.
#
# Comments stay out of the `RUN` below: a `#` inside a backslash continuation
# is a shell comment once the lines are joined, and it would take the rest of
# the command with it.
ARG VERSION=0.0.0-dev
ENV FIRETOWER_WORKER_ARTIFACTS=/usr/share/firetower/workers
RUN set -eu; \
    mkdir -p "$FIRETOWER_WORKER_ARTIFACTS"; \
    released=0; \
    case "$VERSION" in \
        *[!0-9.]*) ;; \
        [0-9]*.[0-9]*.[0-9]*) released=1 ;; \
    esac; \
    got=0; missing=""; \
    for shape in darwin-arm64 darwin-x86_64 linux-x86_64 linux-arm64; do \
        asset="firetower-worker-$shape.tar.gz"; \
        if curl -fsSL --retry 3 -o "$FIRETOWER_WORKER_ARTIFACTS/$asset" \
            "https://github.com/firetower-cloud/firetower/releases/download/firetower-v$VERSION/$asset"; then \
            got=$((got + 1)); \
        else \
            rm -f "$FIRETOWER_WORKER_ARTIFACTS/$asset"; \
            missing="$missing $shape"; \
        fi; \
    done; \
    ls -la "$FIRETOWER_WORKER_ARTIFACTS"; \
    if [ "$got" -eq 0 ] && [ "$released" -eq 1 ]; then \
        echo "ERROR: firetower-v$VERSION has no worker for any platform, so this control plane could not install one onto any machine. Publish the release's worker assets and build again." >&2; \
        exit 1; \
    fi; \
    if [ -n "$missing" ]; then \
        echo "WARNING: no worker in this image for:$missing. Machines of those shapes download from the release instead, and are refused by name if it has none."; \
    fi

# The root key, the token, and anything else this install owns. A volume in the
# compose file: losing it means every stored credential has to be added again.
ENV FIRETOWER_HOME=/var/lib/firetower
RUN mkdir -p "$FIRETOWER_HOME"
VOLUME /var/lib/firetower

# A home on the volume rather than under the container's own root, which is
# thrown away every time this image is upgraded.
#
# Nothing runs an agent in here any more, so this is the control plane's own:
# where ssh keeps what it is given and where anything else that wants `$HOME`
# finds one that outlives the container.
ENV HOME=/var/lib/firetower/home
RUN mkdir -p "$HOME"

# A container that only listened on loopback would be reachable by nothing.
# Firetower refuses to bind this without authentication configured, so the two
# settings belong next to each other.
ENV FIRETOWER_BIND=0.0.0.0
ENV FIRETOWER_PORT=4400

# So the control plane knows its filesystem is not the operator's.
#
# It matters for one message: a key path is read in here, and `~/.ssh/id_ed25519`
# names a file that exists on their machine and not in this one. Saying "no such
# file" alone sends them to check the wrong filesystem.
#
# Set from the image rather than sniffed from `/.dockerenv`, so it is a fact
# about how this was built instead of a guess about where it is running.
ENV FIRETOWER_CONTAINER=1

EXPOSE 4400

ARG VERSION=0.0.0-dev
LABEL org.opencontainers.image.version="$VERSION" \
      org.opencontainers.image.title="Firetower" \
      org.opencontainers.image.description="Run any coding agent, on your own servers, from anywhere." \
      org.opencontainers.image.source="https://github.com/firetower-cloud/firetower" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

# `/readyz` rather than `/healthz`: a control plane that cannot reach its
# database is up and useless, and compose should wait for the second thing.
HEALTHCHECK --interval=10s --timeout=3s --start-period=30s --retries=6 \
    CMD ["/usr/local/bin/firetower", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/firetower"]
CMD ["serve"]
