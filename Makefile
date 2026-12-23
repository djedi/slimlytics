SHELL := /bin/bash
.DEFAULT_GOAL := help

.PHONY: help setup env tracker test test-backend test-cli test-frontend test-tracker check build up open dev dev-logs sync-account geoip probe-drill rollback-drill down logs clean deploy

help:
	@printf '%s\n' \
	  'make setup          Install frontend and tracker dependencies' \
	  'make env            Generate .env with secure random secrets' \
	  'make test           Run every automated test' \
	  'make check          Format/lint/type-check all code' \
	  'make build          Build backend, CLI, tracker, and frontend' \
	  'make deploy         Back up, deploy, and verify production' \
	  'make up             Start the production-like Docker stack and open it (NO_OPEN=1 to skip)' \
	  'make open           Open the running Docker stack in a browser' \
	  'make dev            Start the Docker stack with live reload' \
	  'make dev-logs       Follow live-reload frontend and backend logs' \
	  'make sync-account   Copy the SYNC_EMAIL account from a remote deployment into local Docker' \
	  'make geoip          Download the free DB-IP City and ASN Lite databases (locations, hosting networks)' \
	  'make probe-drill    Prove the external availability probe alerts and recovers (local only)' \
	  'make rollback-drill Prove failed deploys roll back only to compatible known-good releases (local only)' \
	  'make down           Stop the Docker stack' \
	  'make logs           Follow Docker logs'

setup:
	npm --prefix tracker ci
	npm --prefix frontend ci

env:
	./scripts/generate-env.sh

tracker:
	npm --prefix tracker run build
	cp tracker/dist/slimlytics.js frontend/static/tracker.js
	cp tracker/dist/slimlytics.js frontend/static/s.js
	mkdir -p frontend/src/lib/server/generated
	cp tracker/dist/slimlytics.js frontend/src/lib/server/generated/tracker.iife.txt

test: test-backend test-cli test-tracker test-frontend
	node --test scripts/server-log-forwarder.test.mjs scripts/availability-probe.test.mjs
	python3 .github/scripts/local_pr_review_test.py -v
	python3 -I scripts/release_compat_test.py -v

test-backend:
	cargo test --manifest-path backend/Cargo.toml --all-targets

test-cli:
	cargo test --manifest-path cli/Cargo.toml --all-targets

test-tracker:
	npm --prefix tracker test -- --run

test-frontend:
	npm --prefix frontend test -- --run

check:
	cargo fmt --manifest-path backend/Cargo.toml --all -- --check
	cargo clippy --manifest-path backend/Cargo.toml --all-targets -- -D warnings
	cargo fmt --manifest-path cli/Cargo.toml --all -- --check
	cargo clippy --manifest-path cli/Cargo.toml --all-targets -- -D warnings
	sh -n scripts/install-cli.sh
	bash -n scripts/deploy-production.sh
	bash -n scripts/rollback-drill.sh
	bash -n scripts/build-prebuilt.sh
	node --check scripts/server-log-forwarder.mjs
	node --check scripts/availability-probe.mjs
	npm --prefix tracker run check
	npm --prefix frontend run check

build: tracker
	cargo build --manifest-path backend/Cargo.toml --release --locked
	cargo build --manifest-path cli/Cargo.toml --release --locked
	npm --prefix frontend run build
	node frontend/scripts/verify-api-docs-build.mjs

deploy:
	./scripts/deploy-production.sh

up:
	@test -f .env || (echo 'Copy .env.example to .env and replace every placeholder first.' >&2; exit 1)
	docker compose up --build -d --wait
	@$(MAKE) --no-print-directory open

# Open the stack in the default browser at Caddy's published address. Skip with NO_OPEN=1.
open:
	@url="http://$$(docker compose port caddy 80 | sed 's/^0\.0\.0\.0:/localhost:/')"; \
	echo "Slimlytics running at $$url"; \
	if [ -z "$(NO_OPEN)" ]; then \
	  if command -v open >/dev/null; then open "$$url"; \
	  elif command -v xdg-open >/dev/null; then xdg-open "$$url" >/dev/null 2>&1; fi; \
	fi

DEV_COMPOSE := docker compose -f compose.yaml -f compose.dev.yaml

dev:
	@test -f .env || (echo 'Copy .env.example to .env and replace every placeholder first.' >&2; exit 1)
	$(DEV_COMPOSE) up --build -d
	@echo 'Live reload running at http://localhost:$${HTTP_PORT:-8080} — follow with: make dev-logs'

dev-logs:
	$(DEV_COMPOSE) logs -f frontend backend

sync-account:
	./scripts/sync-account.sh $(SYNC_ARGS)

geoip:
	./scripts/update-geoip.sh
	@if docker compose ps --status running --services 2>/dev/null | grep -qx backend; then \
	  docker compose restart backend >/dev/null && echo 'Backend restarted with the GeoIP database.'; fi

probe-drill:
	node scripts/availability-probe.mjs --drill

rollback-drill:
	bash scripts/rollback-drill.sh

down:
	docker compose down

logs:
	docker compose logs -f

clean:
	cargo clean --manifest-path backend/Cargo.toml
	cargo clean --manifest-path cli/Cargo.toml
	rm -rf frontend/.svelte-kit frontend/build tracker/dist tracker/django/slimlytics_django/static tracker/wordpress/slimlytics/assets tracker/shopify/extensions/slimlytics/assets frontend/static/tracker.js frontend/static/s.js
