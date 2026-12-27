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

val isPlay = providers.environmentVariable("VITE_ANDROID_DISTRIBUTION").orNull == "play"

// Play's upload key is deliberately separate from the GitHub APK signing key.
// Neither properties file is committed. A Play build without its own upload
// key must never fall back to the GitHub key.
val keystoreProperties = Properties().apply {
    val propFile = rootProject.file(if (isPlay) "play-keystore.properties" else "keystore.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}
val hasReleaseKey = keystoreProperties.containsKey("storeFile")
val isNightly = providers.environmentVariable("OPENREMOTE_ANDROID_NIGHTLY").orNull == "1"
check(!isPlay || !isNightly) { "A Play build cannot use the nightly package." }

android {
    compileSdk = 37
    namespace = "space.moreweb.openremote"
    if (isNightly) {
        // Only the sideloaded nightly can request a package install.
        sourceSets.getByName("release").manifest.srcFile("src/nightly/AndroidManifest.xml")
    }
    signingConfigs {
        if (hasReleaseKey) {
            create("release") {
                storeFile = file(keystoreProperties.getProperty("storeFile"))
                storePassword = keystoreProperties.getProperty("password")
                keyAlias = keystoreProperties.getProperty("keyAlias")
                keyPassword = keystoreProperties.getProperty("password")
            }
        }
    }
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        // Keep the Kotlin and Tauri JNI namespace while installing into
        // a separate Android package and data directory for nightly.
        applicationId = if (isNightly) "space.moreweb.openremote.nightly" else "space.moreweb.openremote"
        manifestPlaceholders["appLabel"] = if (isNightly) "RMA Nightly" else "@string/app_name"
        manifestPlaceholders["activityLabel"] = if (isNightly) "RMA Nightly" else "@string/main_activity_title"
        // API 26 (Android 8) is the release floor - decision D9 in
        // Documentation/openremote-android.md.
        minSdk = 26
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            // A debug build has a key of its own, so it installs beside the
            // released app instead of being refused in its place.
            applicationIdSuffix = ".dev"
            manifestPlaceholders["appLabel"] = "RMA Dev"
            manifestPlaceholders["activityLabel"] = "RMA Dev"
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
            if (hasReleaseKey) {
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
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
