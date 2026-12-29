plugins {
    java
    id("org.jetbrains.dokka") version "2.3.0"
}

repositories { mavenCentral() }

val referenceClasspath by configurations.creating {
    isCanBeConsumed = false
}

dependencies {
    referenceClasspath("org.jetbrains.kotlin:kotlin-stdlib:2.5.0")
    referenceClasspath("org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm:1.8.0")
}

layout.buildDirectory.set(file(providers.gradleProperty("bigipDokkaWork").get()))

val javaClasses = file(providers.gradleProperty("bigipJavaClasses").get())

dokka {
    dokkaPublications.html {
        moduleName.set("bigip-kotlin")
        outputDirectory.set(file(providers.gradleProperty("bigipOutput").get()))
    }
    dokkaSourceSets.configureEach {
        sourceRoots.from(rootDir.resolve("../../bindings/kotlin/src"))
        classpath.from(javaClasses, referenceClasspath)
        includes.from(rootDir.resolve("module.md"))
    }
}
