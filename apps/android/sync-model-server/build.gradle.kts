plugins { alias(libs.plugins.kotlin.jvm) }

java { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    api(project(":sync-core"))
    testImplementation(libs.junit)
}

// A Coach message's shapes, read from the contract as the backend reads them.
tasks.processResources {
    from(rootProject.file("../../packages/api-contract/gym/domain/coach-message.schema.json")) { into("gym") }
}

tasks.test {
    inputs.dir(rootProject.file("../../packages/api-contract/sync"))
    systemProperty("windmill.contract", rootProject.file("../../packages/api-contract").absolutePath)
    testLogging { events("failed", "standardOut") }
}
