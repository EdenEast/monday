# PowerShell is always there on Windows; Git's `sh` may not be on the PATH.
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]

# List the recipes
default:
    @just --list

# Test the script Monday runs inside Obsidian (needs node)
test-obsidian-js:
    node --test crates/core/src/obsidian/note.test.mjs

# Build Monday
[working-directory: 'crates/monday']
build:
    npm install --no-audit --no-fund
    npm run tauri -- build --no-bundle -- --locked

# Build Monday and run it on your meetings
[working-directory: 'crates/monday']
run: build
    ../../target/release/monday

# Build the Windows installer, in target/release/bundle/nsis/
[windows]
[working-directory: 'crates/monday']
installer: build
    ./scripts/vc-runtime.ps1
    npm run tauri -- bundle --config src-tauri/tauri.installer.conf.json

# Build the Linux AppImage, in target/release/bundle/appimage/
[linux]
[working-directory: 'crates/monday']
appimage: build
    npm run tauri -- bundle --bundles appimage --config src-tauri/tauri.appimage.conf.json

# Build Monday in debug mode
[working-directory: 'crates/monday']
build-debug:
    npm install --no-audit --no-fund
    npm run tauri -- build --debug --no-bundle -- --locked

# Build Monday in debug mode and run it on your meetings
[working-directory: 'crates/monday']
run-debug: build-debug
    ../../target/debug/monday

[working-directory: 'crates/monday']
debug: run-debug

# Run Monday in debug mode and open the quick setup guide (saves choices)
[working-directory: 'crates/monday']
welcome: build-debug
    ../../target/debug/monday --welcome

# Run Monday in debug mode and preview the quick setup guide without saving changes
[working-directory: 'crates/monday']
welcome-preview: build-debug
    ../../target/debug/monday --welcome-preview

# Run Monday in debug mode against a fresh temporary data folder and isolated WebView profile
[windows]
welcome-clean: build-debug
    $dir = Join-Path (Get-Location) ("target/tmp-welcome-" + [guid]::NewGuid().ToString("N").Substring(0, 8)); New-Item -ItemType Directory -Force -Path $dir | Out-Null; $env:MONDAY_DATA_DIR = $dir; $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $dir "webview"; ./target/debug/monday.exe

[unix]
welcome-clean: build-debug
    dir="$(mktemp -d "${PWD}/target/tmp-welcome-XXXXXX")" && MONDAY_DATA_DIR="$dir" ./target/debug/monday

# Serve the user guide website, reloading as you edit (needs node)
[working-directory: 'docs']
docs:
    npm install --no-audit --no-fund
    npm run dev -- --open

# Take the README and docs screenshots, into target/screenshots
[working-directory: 'crates/monday']
screenshots:
    npm install --no-audit --no-fund
    node scripts/screenshots.mjs

# Replace the screenshots on the `media` branch, which the README and docs link to
[unix]
screenshots-publish remote="origin": screenshots
    #!/usr/bin/env bash
    # One commit with no history, force-pushed, so old images never pile up
    # in the repository. Nothing is pushed when the images have not changed.
    set -euo pipefail
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    mkdir -p "$tmp/tree/screenshots"
    cp target/screenshots/*.png "$tmp/tree/screenshots/"
    export GIT_INDEX_FILE="$tmp/index"
    git --work-tree="$tmp/tree" add --all
    tree="$(git write-tree)"
    if git fetch --quiet "{{ remote }}" media 2>/dev/null && [ "$(git rev-parse 'FETCH_HEAD^{tree}')" = "$tree" ]; then
        echo "The media branch already has these screenshots."
        exit 0
    fi
    commit="$(git commit-tree "$tree" -m "media: screenshots for the README and docs")"
    git push --force "{{ remote }}" "$commit:refs/heads/media"

# Android tooling comes from the flake's `android` shell.
android := "nix develop .#android --command"
# Where `monday-cli` and its library go on the device.
android_dir := "/data/local/tmp/monday"
# Must match the ONNX Runtime version `ort-sys` expects.
android_ort_version := "1.31.0"
android_ort_sha256 := "72683787a80d0608a3121b967d8e1239aef48286826661c953211626690540a7"

# Fetch Microsoft's ONNX Runtime for Android
[unix]
android-ort:
    #!/usr/bin/env bash
    # Used instead of the build `ort` downloads by default: that x86_64 build
    # needs AVX2 and BMI, so it crashes on emulators on older CPUs. One
    # source for both ABIs keeps phones and the emulator alike.
    set -euo pipefail
    dir=target/android-ort/{{ android_ort_version }}
    [ -d "$dir/jni" ] && exit 0
    mkdir -p "$dir"
    aar="$dir/onnxruntime-android.aar"
    curl -fsSLo "$aar" "https://repo1.maven.org/maven2/com/microsoft/onnxruntime/onnxruntime-android/{{ android_ort_version }}/onnxruntime-android-{{ android_ort_version }}.aar"
    echo "{{ android_ort_sha256 }}  $aar" | sha256sum -c --quiet
    unzip -q "$aar" 'jni/*' -d "$dir"
    rm "$aar"

# Build monday-cli for Android: abi is x86_64 (emulator) or arm64-v8a (phone)
[unix]
android-cli abi="x86_64": android-ort
    ORT_LIB_PATH="$PWD/target/android-ort/{{ android_ort_version }}/jni/{{ abi }}" ORT_PREFER_DYNAMIC_LINK=1 \
        {{ android }} cargo ndk -t {{ abi }} -P 26 build --release -p monday-cli

# Build monday-cli and copy it to the connected device or emulator
[unix]
android-push abi="x86_64": (android-cli abi)
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ abi }}" in
        x86_64) triple=x86_64-linux-android ;;
        arm64-v8a) triple=aarch64-linux-android ;;
        *) echo "unknown abi: {{ abi }}" >&2; exit 1 ;;
    esac
    {{ android }} sh -c '
        adb shell mkdir -p {{ android_dir }}/data
        adb push target/'"$triple"'/release/monday-cli {{ android_dir }}/
        adb push target/android-ort/{{ android_ort_version }}/jni/{{ abi }}/libonnxruntime.so {{ android_dir }}/
    '

# Run the pushed monday-cli on the device, with its data in the device folder
[unix]
android-run *args:
    {{ android }} adb shell "cd {{ android_dir }} && LD_LIBRARY_PATH=. ./monday-cli --data-dir data {{ args }}"

# Build the Android app as a debug APK, "Monday Debug" (app.monday.debug), which installs beside the release app: abi is arm64-v8a (phone) or x86_64 (emulator)
[unix]
android-apk abi="arm64-v8a": android-ort
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ abi }}" in
        x86_64) target=x86_64 ;;
        arm64-v8a) target=aarch64 ;;
        *) echo "unknown abi: {{ abi }}" >&2; exit 1 ;;
    esac
    # The app links ONNX Runtime dynamically, so the APK carries it. The
    # other ABI's libraries go, or this APK would carry them too.
    ort="$PWD/target/android-ort/{{ android_ort_version }}/jni/{{ abi }}"
    libs=crates/monday/src-tauri/gen/android/app/src/main/jniLibs
    rm -rf "$libs"
    mkdir -p "$libs/{{ abi }}"
    cp "$ort/libonnxruntime.so" "$libs/{{ abi }}/"
    cd crates/monday
    # Gradle packs into the old APK in place and keeps its dead space.
    rm -rf src-tauri/gen/android/app/build/outputs/apk
    npm install --no-audit --no-fund
    # Without debug info: with it the Rust library is over 300 MB, too big
    # to send to a phone.
    ORT_LIB_PATH="$ort" ORT_PREFER_DYNAMIC_LINK=1 \
        CARGO_PROFILE_DEV_DEBUG=false CARGO_PROFILE_DEV_STRIP=debuginfo \
        nix develop ../..#android --command \
        npm run tauri -- android build --debug --apk --target "$target"
    # Named by ABI, so the phone's and the emulator's APKs can sit side by side.
    cd ../..
    mkdir -p target/android-apk
    apk=target/android-apk/monday-{{ abi }}-debug.apk
    cp crates/monday/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk "$apk"
    echo "$PWD/$apk"

# Install the debug APK on the connected device or emulator (set ANDROID_SERIAL to pick one)
[unix]
android-install abi="arm64-v8a":
    {{ android }} adb install -r target/android-apk/monday-{{ abi }}-debug.apk

# Create a local Android signing keystore outside the repo (idempotent): kind is release or debug
[unix]
android-keystore kind="release":
    #!/usr/bin/env bash
    set -euo pipefail
    dir="${XDG_CONFIG_HOME:-$HOME/.config}/monday"
    case "{{ kind }}" in
        release) name=android-release.jks; props="$dir/android-keystore.properties" ;;
        # Optional: shared so debug builds from any machine update each other.
        debug) name=android-debug.jks; props="$dir/android-debug-keystore.properties" ;;
        *) echo "unknown kind: {{ kind }}" >&2; exit 1 ;;
    esac
    keystore="$dir/$name"
    if [ -e "$keystore" ] || [ -e "$props" ]; then
        echo "Keystore already exists:"
        [ -e "$keystore" ] && echo "  $keystore"
        [ -e "$props" ] && echo "  $props"
        exit 0
    fi
    mkdir -p "$dir"
    chmod 700 "$dir"
    password="$(dd if=/dev/urandom bs=24 count=1 2>/dev/null | od -An -tx1 | tr -d ' \n')"
    umask 077
    {{ android }} keytool -genkeypair -v \
        -keystore "$keystore" \
        -storetype PKCS12 \
        -alias monday \
        -keyalg RSA \
        -keysize 4096 \
        -validity 10000 \
        -storepass "$password" \
        -keypass "$password" \
        -dname "CN=Monday, O=Monday"
    printf 'storeFile=%s\nstorePassword=%s\nkeyAlias=monday\nkeyPassword=%s\n' \
        "$name" "$password" "$password" > "$props"
    chmod 600 "$keystore" "$props"
    echo "Created {{ kind }} keystore at $keystore"
    echo "Signing properties saved to $props (back both up outside the repo)."

# Build the Android app as a release-signed APK: abi is arm64-v8a (phone) or x86_64 (emulator)
[unix]
android-release abi="arm64-v8a": android-ort
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ abi }}" in
        x86_64) target=x86_64 ;;
        arm64-v8a) target=aarch64 ;;
        *) echo "unknown abi: {{ abi }}" >&2; exit 1 ;;
    esac
    ort="$PWD/target/android-ort/{{ android_ort_version }}/jni/{{ abi }}"
    libs=crates/monday/src-tauri/gen/android/app/src/main/jniLibs
    rm -rf "$libs"
    mkdir -p "$libs/{{ abi }}"
    cp "$ort/libonnxruntime.so" "$libs/{{ abi }}/"
    cd crates/monday
    rm -rf src-tauri/gen/android/app/build/outputs/apk
    npm install --no-audit --no-fund
    ORT_LIB_PATH="$ort" ORT_PREFER_DYNAMIC_LINK=1 \
        CARGO_PROFILE_RELEASE_STRIP=symbols \
        nix develop ../..#android --command \
        npm run tauri -- android build --apk --target "$target"
    cd ../..
    mkdir -p target/android-apk
    apk=target/android-apk/monday-{{ abi }}-release.apk
    cp crates/monday/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk "$apk"
    {{ android }} sh -c '"$ANDROID_HOME"/build-tools/*/apksigner verify --print-certs "$1"' -- "$apk"
    ls -lh "$apk"

# Install the release-signed APK on the connected device or emulator (set ANDROID_SERIAL to pick one)
[unix]
android-install-release abi="arm64-v8a":
    {{ android }} adb install -r target/android-apk/monday-{{ abi }}-release.apk

# Start a headless emulator, creating its virtual device on first use
[unix]
android-emulator:
    #!/usr/bin/env bash
    set -euo pipefail
    {{ android }} sh -c '
        if ! avdmanager list avd -c 2>/dev/null | grep -qx monday; then
            echo no | avdmanager create avd -n monday -d pixel_7 \
                -k "system-images;android-36;default;x86_64"
            sed -i "s/^hw.ramSize=.*/hw.ramSize=4096/" ~/.android/avd/monday.avd/config.ini
        fi
        exec emulator -avd monday -no-window -no-audio -no-boot-anim -no-snapshot \
            -gpu swiftshader_indirect -partition-size 8192 -cores 4
    '

# Cleanup Monday's build directories
[unix]
cleanup:
    if [ -d ./target ]; then rm -rf ./target; fi
    if [ -d ./crates/monday/node_modules ]; then rm -rf ./crates/monday/node_modules; fi
    if [ -d ./crates/monday/src-tauri/target ]; then rm -rf ./crates/monday/src-tauri/target; fi

# Cleanup Monday's build directories
[windows]
cleanup:
    if (Test-Path -LiteralPath ./target -PathType Container) { Remove-Item -LiteralPath ./target -Force -Recurse -ErrorAction Stop }
    if (Test-Path -LiteralPath ./crates/monday/node_modules -PathType Container) { Remove-Item -LiteralPath ./crates/monday/node_modules -Force -Recurse -ErrorAction Stop }
    if (Test-Path -LiteralPath ./crates/monday/src-tauri/target -PathType Container) { Remove-Item -LiteralPath ./crates/monday/src-tauri/target -Force -Recurse -ErrorAction Stop }
