package works.windmill.app

import io.sentry.SentryEvent
import io.sentry.protocol.App
import io.sentry.protocol.Contexts
import io.sentry.protocol.DebugImage
import io.sentry.protocol.DebugMeta
import io.sentry.protocol.Device
import io.sentry.protocol.Mechanism
import io.sentry.protocol.OperatingSystem
import io.sentry.protocol.SdkVersion
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import io.sentry.protocol.SentryThread

// What of a report leaves the phone, each thing by its name, so whatever else Sentry finds, now or later, stays here.
object SentReport {
    fun from(found: SentryEvent): SentryEvent {
        val report = SentryEvent()
        report.eventId = found.eventId
        report.timestamp = found.timestamp
        report.level = found.level
        report.release = found.release
        report.environment = found.environment
        report.platform = found.platform
        report.sdk = found.sdk?.let { SdkVersion(it.name, it.version) }

        report.threads = found.threads?.map(::thread)
        report.exceptions = found.exceptions?.map(::exception)
        found.debugMeta?.images?.let { images ->
            val meta = DebugMeta()
            meta.images = images.map(::image)
            report.debugMeta = meta
        }
        fillContexts(report.contexts, found.contexts)

        return report
    }

    private fun thread(found: SentryThread): SentryThread {
        val thread = SentryThread()
        thread.id = found.id
        thread.name = found.name
        thread.priority = found.priority
        thread.state = found.state
        thread.setCrashed(found.isCrashed())
        thread.setCurrent(found.isCurrent())
        thread.setDaemon(found.isDaemon())
        thread.setMain(found.isMain())
        thread.stacktrace = found.stacktrace?.let(::stack)
        return thread
    }

    private fun exception(found: SentryException): SentryException {
        val exception = SentryException()
        exception.type = found.type
        exception.module = found.module
        exception.threadId = found.threadId
        exception.stacktrace = found.stacktrace?.let(::stack)
        exception.mechanism = found.mechanism?.let(::mechanism)
        return exception
    }

    private fun mechanism(found: Mechanism): Mechanism {
        val mechanism = Mechanism()
        mechanism.type = found.type
        mechanism.setHandled(found.isHandled())
        mechanism.synthetic = found.synthetic
        mechanism.exceptionId = found.exceptionId
        mechanism.parentId = found.parentId
        mechanism.setExceptionGroup(found.isExceptionGroup())
        return mechanism
    }

    // A processor's registers stay behind: eight bytes of a person's words fit into one.
    private fun stack(found: SentryStackTrace): SentryStackTrace {
        val stack = SentryStackTrace()
        stack.frames = found.frames?.map(::frame)
        stack.snapshot = found.snapshot
        stack.instructionAddressAdjustment = found.instructionAddressAdjustment
        return stack
    }

    private fun frame(found: SentryStackFrame): SentryStackFrame {
        val frame = SentryStackFrame()
        frame.filename = found.filename
        frame.function = found.function
        frame.rawFunction = found.rawFunction
        frame.symbol = found.symbol
        frame.module = found.module
        frame.`package` = found.`package`?.let(::fileName)
        frame.lineno = found.lineno
        frame.colno = found.colno
        frame.platform = found.platform
        frame.setInApp(found.isInApp())
        frame.setNative(found.isNative())
        frame.instructionAddr = found.instructionAddr
        frame.symbolAddr = found.symbolAddr
        frame.imageAddr = found.imageAddr
        frame.addrMode = found.addrMode
        return frame
    }

    private fun image(found: DebugImage): DebugImage {
        val image = DebugImage()
        image.type = found.type
        image.uuid = found.uuid
        image.debugId = found.debugId
        image.codeId = found.codeId
        image.codeFile = found.codeFile?.let(::fileName)
        image.imageAddr = found.imageAddr
        image.setImageSize(found.imageSize)
        image.arch = found.arch
        return image
    }

    // Android draws a folder's name for each installation of an app, and that would tell one installation from another.
    private fun fileName(path: String): String = path.substringAfterLast('/')

    private fun fillContexts(contexts: Contexts, found: Contexts) {
        found.app?.let {
            val app = App()
            app.appIdentifier = it.appIdentifier
            app.appName = it.appName
            app.appVersion = it.appVersion
            app.appBuild = it.appBuild
            contexts.setApp(app)
        }
        found.device?.let {
            val device = Device()
            device.manufacturer = it.manufacturer
            device.model = it.model
            device.archs = it.archs
            contexts.setDevice(device)
        }
        found.operatingSystem?.let {
            val system = OperatingSystem()
            system.name = it.name
            system.version = it.version
            system.build = it.build
            system.kernelVersion = it.kernelVersion
            contexts.setOperatingSystem(system)
        }
    }
}
