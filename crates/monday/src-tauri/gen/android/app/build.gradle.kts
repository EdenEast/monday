import java.io.File
import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Release signing stays out of the repo (#54): MONDAY_KEYSTORE_PROPERTIES, then
// a local gen/android/keystore.properties, then ~/.config/monday/android-keystore.properties.
val keystorePropertiesFile: File? = sequenceOf(
    System.getenv("MONDAY_KEYSTORE_PROPERTIES")?.takeIf { it.isNotBlank() }?.let { File(it) },
    rootProject.file("keystore.properties"),
    File(
        System.getenv("XDG_CONFIG_HOME")?.takeIf { it.isNotBlank() }
            ?: "${System.getProperty("user.home")}/.config",
        "monday/android-keystore.properties",
    ),
).filterNotNull().firstOrNull { it.exists() }

val keystoreProperties = Properties().apply {
    keystorePropertiesFile?.inputStream()?.use { load(it) }
}

val releaseStoreFile: File? = keystoreProperties.getProperty("storeFile")
    ?.takeIf { it.isNotBlank() }
    ?.let { raw ->
        val candidate = File(raw)
        if (candidate.isAbsolute) candidate else File(keystorePropertiesFile!!.parentFile, raw)
    }

val hasReleaseSigning = releaseStoreFile != null
    && releaseStoreFile.exists()
    && !keystoreProperties.getProperty("storePassword").isNullOrBlank()
    && !keystoreProperties.getProperty("keyAlias").isNullOrBlank()
    && !keystoreProperties.getProperty("keyPassword").isNullOrBlank()

android {
    compileSdk = 36
    namespace = "app.monday"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "app.monday"
        minSdk = 26
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = releaseStoreFile
                storePassword = keystoreProperties.getProperty("storePassword")
                keyAlias = keystoreProperties.getProperty("keyAlias")
                keyPassword = keystoreProperties.getProperty("keyPassword")
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

if (!hasReleaseSigning) {
    tasks.matching { it.name.contains("Release") && (it.name.startsWith("package") || it.name.startsWith("assemble")) }
        .configureEach {
            doFirst {
                throw org.gradle.api.GradleException(
                    "Android release signing is not configured. Run `just android-keystore` or set " +
                        "MONDAY_KEYSTORE_PROPERTIES (with storeFile, storePassword, keyAlias, keyPassword)."
                )
            }
        }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
