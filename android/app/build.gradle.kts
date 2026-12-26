plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Release signing comes only from the environment (the release workflow sets it from repository
// secrets). Without these variables release APKs stay unsigned; keystores never live in the repo.
val signingVariables = listOf(
    "SIDEDECK_KEYSTORE_FILE",
    "SIDEDECK_KEYSTORE_PASSWORD",
    "SIDEDECK_KEY_ALIAS",
    "SIDEDECK_KEY_PASSWORD",
)
val signingEnv = signingVariables.associateWith { System.getenv(it).orEmpty() }
val missingSigningVariables = signingEnv.filterValues { it.isEmpty() }.keys
if (missingSigningVariables.isNotEmpty() && missingSigningVariables.size < signingVariables.size) {
    throw GradleException("Incomplete release signing setup, missing: ${missingSigningVariables.joinToString()}")
}

android {
    namespace = "io.github.yacoanix.sidedeck"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.yacoanix.sidedeck"
        minSdk = 26
        targetSdk = 35
        // scripts/bump-version.mjs keeps versionCode and versionName in sync with the desktop app.
        versionCode = 10002
        versionName = "0.1.0-beta.2"
    }

    val releaseSigning = if (missingSigningVariables.isEmpty()) {
        signingConfigs.create("release") {
            storeFile = file(signingEnv.getValue("SIDEDECK_KEYSTORE_FILE"))
            storePassword = signingEnv.getValue("SIDEDECK_KEYSTORE_PASSWORD")
            keyAlias = signingEnv.getValue("SIDEDECK_KEY_ALIAS")
            keyPassword = signingEnv.getValue("SIDEDECK_KEY_PASSWORD")
        }
    } else {
        null
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = releaseSigning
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
    // QR decoding for pairing: ZXing core only (Apache-2.0, plain Java, no Google Play Services, no AndroidX).
    implementation("com.google.zxing:core:3.5.3")
    testImplementation("junit:junit:4.13.2")
    // The Android runtime provides org.json; plain JVM unit tests need the same API (test only).
    testImplementation("org.json:json:20240303")
}
