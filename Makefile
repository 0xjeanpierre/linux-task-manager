# Makefile — Linux Task Manager
# Padroniza build, testes, validação Freedesktop/AppStream, instalação FHS/DESTDIR,
# empacotamento (.deb / .tar.gz) e análise de segurança (SonarQube + Trivy).

SHELL := /usr/bin/env bash
.DEFAULT_GOAL := help

export PATH := $(HOME)/.cargo/bin:$(PATH)

APP_NAME    := linux-task-manager
HELPER_NAME := linux-task-manager-helper
APP_ID      := io.github.jpos.LinuxTaskManager
APP_DIR     := app
DATA_DIR    := $(APP_DIR)/data
DIST_DIR    := dist

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' $(APP_DIR)/Cargo.toml | head -n 1)
ARCH    := $(shell uname -m)

# Diretórios padrão GNU / FHS (Linux)
PREFIX      ?= /usr
DESTDIR     ?=
BINDIR      ?= $(PREFIX)/bin
LIBEXECDIR  ?= $(PREFIX)/libexec
DATADIR     ?= $(PREFIX)/share
USER_PREFIX ?= $(HOME)/.local

# Ferramentas e opções
CARGO           ?= cargo
INSTALL         ?= install
PAGE            ?=
APPSTREAM_FLAGS ?= --no-net --override=url-homepage-missing=info

RELEASE_BIN    := $(APP_DIR)/target/release/$(APP_NAME)
RELEASE_HELPER := $(APP_DIR)/target/release/$(HELPER_NAME)

.PHONY: help doctor info deps-apt \
	all build debug release check clean distclean \
	run run-release \
	test fmt fmt-check lint clippy validate qa ci \
	install uninstall install-user uninstall-user \
	deb install-deb update uninstall-deb dist tarball \
	sonar trivy sec sast

# ---------------------------------------------------------------------------
# Ajuda & Diagnóstico
# ---------------------------------------------------------------------------
help: ## Mostra esta ajuda com todos os alvos disponíveis
	@echo "$(APP_NAME) v$(VERSION) ($(ARCH)) — Alvos disponíveis:"
	@echo ""
	@echo "Build:"
	@echo "  make all | release        Compila todo o workspace em modo release"
	@echo "  make build | debug        Compila todo o workspace em modo debug"
	@echo "  make check                Executa cargo check em todos os alvos"
	@echo "  make clean                Remove artefatos de build (target, .scannerwork, dist)"
	@echo "  make distclean            clean + remove relatórios gerados do Trivy"
	@echo ""
	@echo "Execução:"
	@echo "  make run [PAGE=<página>]  Executa em modo dev (CONTROL_PANEL_DEV=1)"
	@echo "                            Páginas: processes, performance, startup, services, programs, system"
	@echo "  make run-release          Compila (se necessário) e executa o binário release"
	@echo ""
	@echo "Qualidade, Testes & Validação Linux:"
	@echo "  make test                 Executa os testes do workspace (cargo test)"
	@echo "  make fmt                  Formata o código Rust (cargo fmt --all)"
	@echo "  make fmt-check            Verifica formatação sem modificar arquivos"
	@echo "  make lint | clippy        Executa cargo clippy com -D warnings"
	@echo "  make validate             Valida .desktop, metainfo.xml (AppStream), polkit e gresource XML"
	@echo "  make qa | ci              Executa fmt-check + lint + test + validate"
	@echo ""
	@echo "Instalação Linux (FHS / Freedesktop):"
	@echo "  sudo make install         Instala em $(PREFIX) (suporta DESTDIR=...)"
	@echo "  sudo make uninstall       Remove os arquivos instalados em $(PREFIX)"
	@echo "  make install-user         Instala apenas para o usuário atual em $(USER_PREFIX)"
	@echo "  make uninstall-user       Remove instalação local em $(USER_PREFIX)"
	@echo ""
	@echo "Empacotamento & Release:"
	@echo "  make deb                  Gera o pacote .deb via app/scripts/build-deb.sh"
	@echo "  make install-deb          Gera (se preciso) e instala o .deb via apt"
	@echo "  make update               Recompila o .deb com o código atual e reinstala (atualiza o app)"
	@echo "  make uninstall-deb       Remove o pacote .deb instalado via apt"
	@echo "  make dist | tarball       Gera tarball FHS + SHA256 em $(DIST_DIR)/"
	@echo ""
	@echo "Segurança (SAST / SCA):"
	@echo "  make sonar                Executa análise SonarQube (sast-sca/sonarqube/sonar-scan.sh)"
	@echo "  make trivy                Executa análise Trivy (sast-sca/trivy/run-trivy.sh)"
	@echo "  make sec | sast           Executa sonar + trivy"
	@echo ""
	@echo "Ambiente:"
	@echo "  make doctor | info        Verifica toolchain, bibliotecas GTK4/libadwaita e ferramentas Linux"
	@echo "  make deps-apt             Instala dependências de build e validação via apt (Debian/Ubuntu/Mint)"
	@echo ""
	@echo "Variáveis configuráveis: PREFIX=$(PREFIX) DESTDIR='$(DESTDIR)' PAGE='$(PAGE)'"

info: doctor
doctor: ## Verifica ferramentas, bibliotecas e configuração do ambiente
	@echo "=== Diagnóstico de Ambiente ==="
	@echo "Projeto     : $(APP_NAME) v$(VERSION) ($(APP_ID))"
	@echo "Arquitetura : $(ARCH)"
	@echo "PREFIX      : $(PREFIX)"
	@echo "DESTDIR     : $(if $(DESTDIR),$(DESTDIR),(vazio))"
	@echo ""
	@echo "--- Toolchain & Ferramentas ---"
	@for cmd in cargo rustc cargo-deb pkg-config desktop-file-validate appstreamcli gtk-update-icon-cache update-desktop-database pkexec lintian docker; do \
		if command -v "$$cmd" >/dev/null 2>&1; then \
			ver=$$("$$cmd" --version 2>/dev/null | head -n 1 || echo "instalado"); \
			printf "  [OK]   %-24s %s\n" "$$cmd" "$$ver"; \
		else \
			printf "  [MISS] %-24s (não encontrado)\n" "$$cmd"; \
		fi; \
	done
	@echo ""
	@echo "--- Bibliotecas pkg-config ---"
	@for lib in gtk4 libadwaita-1; do \
		if pkg-config --exists "$$lib" 2>/dev/null; then \
			printf "  [OK]   %-24s %s\n" "$$lib" "$$(pkg-config --modversion "$$lib")"; \
		else \
			printf "  [MISS] %-24s (instale via 'make deps-apt')\n" "$$lib"; \
		fi; \
	done

deps-apt: ## Instala dependências de compilação e validação no Debian/Ubuntu/Mint
	sudo apt update
	sudo apt install -y libgtk-4-dev libadwaita-1-dev pkg-config build-essential desktop-file-utils appstream

# ---------------------------------------------------------------------------
# Build
# ---------------------------------------------------------------------------
all: release

debug: build
build: ## Compila o workspace em modo debug
	cd $(APP_DIR) && $(CARGO) build --workspace

release: ## Compila o workspace em modo release
	cd $(APP_DIR) && $(CARGO) build --release --workspace

check: ## Executa cargo check em todos os alvos
	cd $(APP_DIR) && $(CARGO) check --workspace --all-targets

clean: ## Limpa artefatos de compilação e staging
	cd $(APP_DIR) && $(CARGO) clean
	rm -rf .scannerwork $(DIST_DIR)

distclean: clean ## Limpa tudo incluindo relatórios gerados do Trivy
	rm -f sast-sca/trivy/reports/*.json sast-sca/trivy/reports/*.txt sast-sca/trivy/reports/*.html

# ---------------------------------------------------------------------------
# Execução
# ---------------------------------------------------------------------------
run: ## Executa o aplicativo em modo de desenvolvimento
	CONTROL_PANEL_PAGE="$(PAGE)" ./$(APP_DIR)/scripts/run-dev.sh

run-release: $(RELEASE_BIN) ## Executa o binário release em modo isolado de desenvolvimento
	CONTROL_PANEL_DEV=1 CONTROL_PANEL_PAGE="$(PAGE)" ./$(RELEASE_BIN)

# ---------------------------------------------------------------------------
# Testes, Qualidade & Validação Freedesktop
# ---------------------------------------------------------------------------
test: ## Executa a suíte de testes do workspace
	cd $(APP_DIR) && $(CARGO) test --workspace

fmt: ## Formata todo o código Rust
	cd $(APP_DIR) && $(CARGO) fmt --all

fmt-check: ## Verifica a formatação do código Rust
	cd $(APP_DIR) && $(CARGO) fmt --all -- --check

clippy: lint
lint: ## Executa clippy tratando warnings como erros
	cd $(APP_DIR) && $(CARGO) clippy --workspace --all-targets -- -D warnings

validate: ## Valida metadados Freedesktop (.desktop, AppStream metainfo, polkit e gresource XML)
	@if command -v desktop-file-validate >/dev/null 2>&1; then \
		desktop-file-validate "$(DATA_DIR)/$(APP_ID).desktop"; \
		echo "[OK] $(DATA_DIR)/$(APP_ID).desktop"; \
	else \
		echo "[SKIP] desktop-file-validate não instalado"; \
	fi
	@if command -v appstreamcli >/dev/null 2>&1; then \
		appstreamcli validate $(APPSTREAM_FLAGS) "$(DATA_DIR)/$(APP_ID).metainfo.xml"; \
		echo "[OK] $(DATA_DIR)/$(APP_ID).metainfo.xml"; \
	else \
		echo "[SKIP] appstreamcli não instalado"; \
	fi
	@python3 -c "import xml.etree.ElementTree as ET, sys; [ET.parse(p) for p in sys.argv[1:]]" \
		"$(DATA_DIR)/$(APP_ID).policy" \
		"$(DATA_DIR)/resources.gresource.xml"
	@echo "[OK] XML syntax ($(APP_ID).policy, resources.gresource.xml)"

ci: qa
qa: fmt-check lint test validate ## Executa pipeline completo de qualidade e validação

# ---------------------------------------------------------------------------
# Instalação Linux (FHS / Freedesktop + DESTDIR)
# ---------------------------------------------------------------------------
$(RELEASE_BIN) $(RELEASE_HELPER):
	@if [ "$$(id -u)" -eq 0 ]; then \
		echo "Erro: execute 'make release' como usuário normal antes de 'sudo make install' (evita arquivos root em $(APP_DIR)/target/)." >&2; \
		exit 1; \
	fi
	$(MAKE) release

install: $(RELEASE_BIN) $(RELEASE_HELPER) ## Instala binários, helper polkit e metadados no sistema (suporta DESTDIR e PREFIX)
	$(INSTALL) -Dm755 "$(RELEASE_BIN)" "$(DESTDIR)$(BINDIR)/$(APP_NAME)"
	$(INSTALL) -Dm755 "$(RELEASE_HELPER)" "$(DESTDIR)$(LIBEXECDIR)/$(APP_NAME)/$(HELPER_NAME)"
	$(INSTALL) -Dm644 "$(DATA_DIR)/$(APP_ID).desktop" "$(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop"
	$(INSTALL) -Dm644 "$(DATA_DIR)/$(APP_ID).metainfo.xml" "$(DESTDIR)$(DATADIR)/metainfo/$(APP_ID).metainfo.xml"
	$(INSTALL) -Dm644 "$(DATA_DIR)/icons/scalable/apps/$(APP_ID).svg" "$(DESTDIR)$(DATADIR)/icons/hicolor/scalable/apps/$(APP_ID).svg"
	$(INSTALL) -Dm644 "$(DATA_DIR)/$(APP_ID).policy" "$(DESTDIR)$(DATADIR)/polkit-1/actions/$(APP_ID).policy"
	@if [ -z "$(DESTDIR)" ]; then \
		command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$(DATADIR)/applications" || true; \
		command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f "$(DATADIR)/icons/hicolor" || true; \
	fi
	@echo ">> Instalado em $(DESTDIR)$(PREFIX)"

uninstall: ## Remove os arquivos instalados por 'make install'
	rm -f "$(DESTDIR)$(BINDIR)/$(APP_NAME)"
	rm -f "$(DESTDIR)$(LIBEXECDIR)/$(APP_NAME)/$(HELPER_NAME)"
	rmdir "$(DESTDIR)$(LIBEXECDIR)/$(APP_NAME)" 2>/dev/null || true
	rm -f "$(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop"
	rm -f "$(DESTDIR)$(DATADIR)/metainfo/$(APP_ID).metainfo.xml"
	rm -f "$(DESTDIR)$(DATADIR)/icons/hicolor/scalable/apps/$(APP_ID).svg"
	rm -f "$(DESTDIR)$(DATADIR)/polkit-1/actions/$(APP_ID).policy"
	@if [ -z "$(DESTDIR)" ]; then \
		command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$(DATADIR)/applications" || true; \
		command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f "$(DATADIR)/icons/hicolor" || true; \
	fi
	@echo ">> Removido de $(DESTDIR)$(PREFIX)"

install-user: $(RELEASE_BIN) ## Instala o aplicativo apenas para o usuário atual (~/.local)
	$(INSTALL) -Dm755 "$(RELEASE_BIN)" "$(USER_PREFIX)/bin/$(APP_NAME)"
	$(INSTALL) -Dm644 "$(DATA_DIR)/$(APP_ID).desktop" "$(USER_PREFIX)/share/applications/$(APP_ID).desktop"
	$(INSTALL) -Dm644 "$(DATA_DIR)/$(APP_ID).metainfo.xml" "$(USER_PREFIX)/share/metainfo/$(APP_ID).metainfo.xml"
	$(INSTALL) -Dm644 "$(DATA_DIR)/icons/scalable/apps/$(APP_ID).svg" "$(USER_PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg"
	@command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$(USER_PREFIX)/share/applications" || true
	@command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f "$(USER_PREFIX)/share/icons/hicolor" || true
	@echo ">> Instalado em $(USER_PREFIX)."
	@echo ">> Nota: ações privilegiadas via pkexec/polkit exigem instalação no sistema ('make release && sudo make install' ou 'make install-deb')."

uninstall-user: ## Remove a instalação local em ~/.local
	rm -f "$(USER_PREFIX)/bin/$(APP_NAME)"
	rm -f "$(USER_PREFIX)/share/applications/$(APP_ID).desktop"
	rm -f "$(USER_PREFIX)/share/metainfo/$(APP_ID).metainfo.xml"
	rm -f "$(USER_PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg"
	@command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$(USER_PREFIX)/share/applications" || true
	@command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f "$(USER_PREFIX)/share/icons/hicolor" || true
	@echo ">> Removido de $(USER_PREFIX)"

# ---------------------------------------------------------------------------
# Empacotamento & Release
# ---------------------------------------------------------------------------
deb: ## Gera o pacote .deb (testes + build release + cargo-deb)
	./$(APP_DIR)/scripts/build-deb.sh

install-deb: ## Gera (se necessário) e instala o pacote .deb via apt
	@deb=$$(ls -t "$(APP_DIR)/target/debian/$(APP_NAME)_"*.deb 2>/dev/null | head -n 1); \
	if [ -z "$$deb" ]; then \
		./$(APP_DIR)/scripts/build-deb.sh; \
		deb=$$(ls -t "$(APP_DIR)/target/debian/$(APP_NAME)_"*.deb 2>/dev/null | head -n 1); \
	fi; \
	cp "$$deb" /tmp/ && sudo apt install --reinstall "/tmp/$$(basename "$$deb")"

update: ## Recompila o .deb a partir do código atual e reinstala por cima da versão instalada
	./$(APP_DIR)/scripts/build-deb.sh
	@deb=$$(ls -t "$(APP_DIR)/target/debian/$(APP_NAME)_"*.deb | head -n 1); \
	cp "$$deb" /tmp/ && sudo apt install --reinstall -y "/tmp/$$(basename "$$deb")"
	@pkill -f "^$(BINDIR)/$(APP_NAME)$$" 2>/dev/null && sleep 1 || true
	@setsid -f "$(BINDIR)/$(APP_NAME)" >/dev/null 2>&1 < /dev/null
	@echo ">> Instalado: $$(dpkg-query -W -f='$${Package} $${Version}' $(APP_NAME)) — app reaberto com a versão nova."

uninstall-deb: ## Remove o pacote .deb instalado via apt
	sudo apt remove "$(APP_NAME)"

tarball: dist
dist: $(RELEASE_BIN) $(RELEASE_HELPER) ## Gera pacote tarball FHS + checksum SHA256 em dist/
	rm -rf "$(CURDIR)/$(DIST_DIR)/$(APP_NAME)-$(VERSION)"
	mkdir -p "$(CURDIR)/$(DIST_DIR)/$(APP_NAME)-$(VERSION)"
	$(MAKE) install DESTDIR="$(CURDIR)/$(DIST_DIR)/$(APP_NAME)-$(VERSION)" PREFIX=/usr
	$(INSTALL) -Dm644 README.md "$(CURDIR)/$(DIST_DIR)/$(APP_NAME)-$(VERSION)/usr/share/doc/$(APP_NAME)/README.md"
	cp -r docs "$(CURDIR)/$(DIST_DIR)/$(APP_NAME)-$(VERSION)/usr/share/doc/$(APP_NAME)/docs"
	tar -C "$(DIST_DIR)" -czf "$(DIST_DIR)/$(APP_NAME)-$(VERSION)-linux-$(ARCH).tar.gz" "$(APP_NAME)-$(VERSION)"
	(cd "$(DIST_DIR)" && sha256sum "$(APP_NAME)-$(VERSION)-linux-$(ARCH).tar.gz" > "$(APP_NAME)-$(VERSION)-linux-$(ARCH).tar.gz.sha256")
	rm -rf "$(CURDIR)/$(DIST_DIR)/$(APP_NAME)-$(VERSION)"
	@echo ">> Pacote gerado: $(DIST_DIR)/$(APP_NAME)-$(VERSION)-linux-$(ARCH).tar.gz"
	@echo ">> Checksum:     $(DIST_DIR)/$(APP_NAME)-$(VERSION)-linux-$(ARCH).tar.gz.sha256"

# ---------------------------------------------------------------------------
# Segurança (SAST / SCA)
# ---------------------------------------------------------------------------
sonar: ## Executa análise estática com SonarQube (Docker)
	bash sast-sca/sonarqube/sonar-scan.sh

trivy: ## Executa análise de vulnerabilidades/secrets/IaC com Trivy (Docker)
	./sast-sca/trivy/run-trivy.sh

sast: sec
sec: sonar trivy ## Executa todas as análises de segurança (SonarQube + Trivy)
