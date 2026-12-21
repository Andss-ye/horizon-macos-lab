lab_error() {
    printf 'Error: %s\n' "$*" >&2
    exit 1
}

lab_setup() {
    cd "$LAB_ROOT"
    [[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] ||
        lab_error "Este laboratorio requiere macOS con Apple Silicon (Terminal sin Rosetta)."
    export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
    if ! command -v rustc >/dev/null && command -v rustup >/dev/null; then
        local rustc_path
        rustc_path="$(rustup which rustc)" || lab_error "Instala Rust estable desde https://rustup.rs/"
        export PATH="$(dirname "$rustc_path"):$PATH"
    fi
    cargo --version && rustc --version ||
        lab_error "Instala Rust estable (1.95 o posterior) desde https://rustup.rs/"

    local java_version
    java_version="$("${JAVA_HOME:+$JAVA_HOME/bin/}javac" -version 2>&1 || true)"
    if [[ "$java_version" != "javac 25" && "$java_version" != javac\ 25.* ]]; then
        JAVA_HOME="$(/usr/libexec/java_home -F -v 25 2>/dev/null)" ||
            lab_error "Instala un JDK 25 (por ejemplo, Eclipse Temurin 25 para macOS ARM64)."
        export JAVA_HOME
    fi

    LAB_BIN="$LAB_ROOT/target/release/horizon-client"
    LAB_PREPARE="$LAB_ROOT/target/release/horizon-prepare"
    LAB_RESOURCES="${HORIZON_RESOURCES:-$LAB_ROOT/.local/horizon-client/26.4.1}"
    case "$LAB_RESOURCES" in /*) ;; *) LAB_RESOURCES="$LAB_ROOT/$LAB_RESOURCES";; esac
    cargo build --locked --release -p horizon-game -p horizon-prepare --bins
}

lab_check_resources() {
    "$LAB_PREPARE" --check --root "$LAB_ROOT" --output "$LAB_RESOURCES"
}

lab_cached_session() {
    local launcher session_file
    for launcher in "${HORIZON_LAUNCHER_BIN:-}" \
                    "$LAB_ROOT"/target/{release,fast,debug}/horizon-launcher \
                    "$(command -v horizon-launcher || true)" \
                    "/Applications/Horizon.app/Contents/MacOS/horizon-launcher" \
                    "${HOME:+$HOME/Applications/Horizon.app/Contents/MacOS/horizon-launcher}" \
                    "$LAB_ROOT"/launcher/target/{release,fast,debug}/horizon-launcher; do
        [[ -n "$launcher" ]] && command -v "$launcher" >/dev/null || continue
        session_file="$(HORIZON_LAUNCHER_NO_SELF_UPDATE=1 "$launcher" account session --cached </dev/null 2>/dev/null)" ||
            continue
        [[ -f "$session_file" && -r "$session_file" && -s "$session_file" ]] || continue
        printf '%s\n' "$session_file"
        return 0
    done
    return 1
}

lab_prepare_resources() {
    lab_check_resources && return 0

    printf '\nFaltan recursos de tu copia de Minecraft: Java Edition 26.4.1.\n'
    printf '  1. Preparar desde tu instalación local (requiere el JAR del servidor).\n'
    printf '  2. Descargar con Horizon Launcher (requiere una cuenta propietaria).\n'
    printf '  3. Indicar una carpeta de recursos ya preparada.\n'
    printf 'Elige 1, 2, 3 o pulsa Intro para salir: '
    local answer server resources launcher
    IFS= read -r answer || return 1
    case "$answer" in
        1)
            server="${HORIZON_SERVER_JAR:-}"
            if [[ -z "$server" ]]; then
                printf 'Ruta completa al server.jar de la versión 26.4.1 (sin comillas): '
                IFS= read -r server || return 1
            fi
            [[ -f "$server" ]] || lab_error "No se encontró el JAR: $server"
            "$LAB_PREPARE" --prepare --complete --server-jar "$server" \
                --root "$LAB_ROOT" --output "$LAB_RESOURCES"
            ;;
        2)
            launcher="${HORIZON_LAUNCHER_BIN:-horizon-launcher}"
            command -v "$launcher" >/dev/null ||
                lab_error "Instala Horizon Launcher e indica la ruta a su ejecutable con HORIZON_LAUNCHER_BIN."
            HORIZON_LAUNCHER_NO_SELF_UPDATE=1 "$launcher" prepare --download
            printf 'Ruta completa a la carpeta preparada (la que contiene horizon-resources.json): '
            IFS= read -r resources || return 1
            [[ -n "$resources" ]] || return 1
            LAB_RESOURCES="$resources"
            ;;
        3)
            printf 'Ruta completa a la carpeta preparada (la que contiene horizon-resources.json): '
            IFS= read -r resources || return 1
            [[ -n "$resources" ]] || return 1
            LAB_RESOURCES="$resources"
            ;;
        *) return 1 ;;
    esac
    lab_check_resources
}
