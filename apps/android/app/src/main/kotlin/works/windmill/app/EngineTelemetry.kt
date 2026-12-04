package works.windmill.app

import works.windmill.platform.telemetry.Telemetry
import works.windmill.sync.engine.EngineOutcome
import works.windmill.sync.engine.EngineTelemetry

private class SyncEngineFailure : Exception()

internal fun engineTelemetry(telemetry: Telemetry) = EngineTelemetry { event ->
    if (event.outcome == EngineOutcome.success) return@EngineTelemetry
    val labels = mapOf("operation" to event.operation.name, "outcome" to event.outcome.name) +
        listOfNotNull(event.code?.let { "failure_kind" to it }, event.status?.let { "status" to "$it" }, event.count?.let { "reads_failed" to "$it" })
    telemetry.event("sync_engine", labels)
    if (event.fault) telemetry.failure("sync_${event.operation.name}", SyncEngineFailure(), labels)
}
