import java.util.Properties

plugins { id("com.android.application") }

// The release key is outside the project. Without it, the build is signed with this PC's debug key.
val key = Properties().apply { File(System.getProperty("user.home"), "Android/vpn-connect-signing/signing.properties").let { if (it.exists()) it.inputStream().use(::load) } }

android {
    namespace = "io.github.mattiafelicepalermo.vpnconnect"
    compileSdk = 35
    defaultConfig {
        applicationId = "io.github.mattiafelicepalermo.vpnconnect"
        minSdk = 28
        targetSdk = 35
        versionCode = 3
        versionName = "0.2.1"
    }
    // Flat folders, so that no path gets too long for Windows
    sourceSets {
        named("main") { manifest.srcFile("../AndroidManifest.xml"); java.srcDirs("../java"); res.srcDirs("../res"); jniLibs.srcDirs("../jniLibs") }
        named("debug") { res.srcDirs("../debug-res") }
        named("test") { java.srcDirs("../test-java") }
    }
    signingConfigs {
        if (key.containsKey("storeFile")) create("release") {
            storeFile = File(key.getProperty("storeFile")); storePassword = key.getProperty("storePassword")
            keyAlias = key.getProperty("keyAlias"); keyPassword = key.getProperty("storePassword")
        }
    }
    buildTypes {
        // The phone gets "release": no debugging, no test certificate.
        release { ndk { abiFilters += "arm64-v8a" }; signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug") }
        // The emulator gets "debug", which also trusts the pretend gateway's certificate.
        debug { ndk { abiFilters += "x86_64" } }
    }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    packaging { jniLibs.keepDebugSymbols += "**/*.so" } // already stripped by native/build.sh
    lint { checkReleaseBuilds = false }
}
dependencies { testImplementation("junit:junit:4.13.2") }
