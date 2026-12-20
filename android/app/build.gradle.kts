plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "io.github.yacoanix.sidedeck"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.yacoanix.sidedeck"
        minSdk = 26
        targetSdk = 35
        // scripts/bump-version.mjs keeps versionCode and versionName in sync with the desktop app.
        versionCode = 10001
        versionName = "0.1.0-beta.1"
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // No signing config on purpose: keystores never live in the repository.
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        warningsAsErrors = false
        abortOnError = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    // The Android runtime provides org.json; plain JVM unit tests need the same API (test only).
    testImplementation("org.json:json:20240303")
}
