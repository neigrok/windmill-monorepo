import pathlib, shutil, subprocess, sys
import xml.etree.ElementTree as xml

MIC = "apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt"
WHOLE = "apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt"

APP_TESTS = ("app", ":app:testProbeUnitTest")
SOURCE_TESTS = ("system", ":system:testDebugUnitTest")

PLANTS = {
    "microphone": ([(APP_TESTS, ["*PhoneMicrophoneTest", "*TalkInAppTest"]), (SOURCE_TESTS, ["*SoundSourceTest"])], [
        ("nothing in the microphone", []),
        ("it is allowed always", [(MIC, "context.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED", "context.checkSelfPermission(RECORD_AUDIO) <= PERMISSION_GRANTED")]),
        ("a call that goes on is not heeded", [(MIC, "if (!silence.begin()) return@withContext MicrophoneEnd.Failed", "silence.begin()")]),
        ("other apps stay silent", [(MIC, "            silence.end()\n", "")]),
        ("it stays open after its end", [(MIC, "                record.release()\n", "                record.audioSessionId\n")]),
        ("other apps play on", [(MIC, "AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE)\n", "AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)\n")]),
        ("other apps hear along", [(MIC, ".setPrivacySensitive(true)", ".setPrivacySensitive(false)")]),
        ("it hears as in a call", [(MIC, "setAudioSource(AudioSource.VOICE_RECOGNITION)", "setAudioSource(AudioSource.VOICE_COMMUNICATION)")]),
        ("earbuds are not looked for", [(MIC, "                earbuds.begin()\n", "")]),
        ("earbuds are kept", [(MIC, "            earbuds.end()\n", "")]),
        ("earbuds that are refused take the app down", [(MIC, "catch (_: RuntimeException) {\n            false", "catch (_: java.io.IOException) {\n            false")]),
        ("earbuds that were not given are let go of", [(MIC, "catch (_: RuntimeException) {\n            false", "catch (_: RuntimeException) {\n            true")]),
        ("earbuds that are not taken back cost the take its end", [(MIC, "catch (_: RuntimeException) {\n            // Android", "catch (_: java.io.IOException) {\n            // Android")]),
        ("earbuds that are given are not known", [(MIC, "worn != null && audio.setCommunicationDevice(worn)", "worn != null && !audio.setCommunicationDevice(worn)")]),
        ("only new earbuds are looked for", [(MIC, " || it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO", "")]),
        ("only old earbuds are looked for", [(MIC, "it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || ", "")]),
        ("the speaker counts as earbuds", [(MIC, "it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || ", "it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER || ")]),
        ("a microphone that is off is told as taken", [(MIC, "if (isMuted && !hasHeard) return MicrophoneEnd.Failed\n", "")]),
        ("a microphone that is taken did not open", [(MIC, "if (isMuted && !hasHeard) return MicrophoneEnd.Failed\n", "if (isMuted) return MicrophoneEnd.Failed\n")]),
        ("silence is heard as sound", [(MIC, "if (isMuted || silence.isBroken) return MicrophoneEnd.Taken", "if (silence.isBroken) return MicrophoneEnd.Taken")]),
        ("a call does not end it", [(MIC, "if (isMuted || silence.isBroken) return MicrophoneEnd.Taken", "if (isMuted) return MicrophoneEnd.Taken")]),
        ("another recording's silence ends it", [(MIC, "it.clientAudioSessionId == record.audioSessionId && it.isClientSilenced", "it.isClientSilenced")]),
        ("another microphone goes on", [(MIC, "            if (source.isGone(record.routedDevice?.id)) return MicrophoneEnd.Gone\n", "")]),
        ("the first sound is never known", [(MIC, "            hasHeard = true\n", "")]),
        ("sounds are half as long", [(MIC, "const val BYTES_A_SOUND = SAMPLES_A_SECOND / 10 * 2", "const val BYTES_A_SOUND = SAMPLES_A_SECOND / 10")]),
        ("a second piece lies over the first", [(MIC, "record.read(sound, filled, sound.size - filled,", "record.read(sound, 0, sound.size - filled,")]),
        ("a piece counts as a sound", [(MIC, "while (filled < sound.size) {", "while (filled == 0) {")]),
        ("a microphone that breaks is asked for ever", [(MIC, "if (read < 0) return null", "if (read < -100) return null")]),
        ("only a lasting loss of the sound ends it", [(MIC, "change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)", "change == AudioManager.AUDIOFOCUS_LOSS)")]),
        ("only a short loss of the sound ends it", [(MIC, "change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)", "change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)")]),
        ("an app that wants others lower ends it", [(MIC, "change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)", "change < 0)")]),
        ("Android's change over counts as gone", [(MIC, "if (hears == null || hears == before) return false", "if (hears == before) return false")]),
        ("putting earbuds on ends it", [(MIC, "return before != null && before !in present()", "return before != null")]),
        ("the first microphone counts as another", [(MIC, "return before != null && before !in present()", "return before !in present()")]),
        ("the microphone before is remembered for good", [(MIC, "        microphone = hears\n", "        microphone = microphone ?: hears\n")]),
    ]),
}


def changed(changes):
    texts = {}
    for file, old, new in changes:
        text = texts.get(file) or pathlib.Path(file).read_text()
        assert text.count(old) == 1, (file, old, text.count(old))
        texts[file] = text.replace(old, new)
    return texts


def ran(suites):
    passed, failed, output = 0, [], ""
    for (module, task), tests in suites:
        results = pathlib.Path("apps/android", module, "build/test-results")
        shutil.rmtree(results, ignore_errors=True)
        chosen = " ".join(f"--tests '{test}'" for test in tests)
        limited = f"ulimit -v 60000000; exec timeout --kill-after=10 900 ./gradlew --no-daemon -q {task} {chosen} --continue"
        output += subprocess.run(["bash", "-c", limited], cwd="apps/android", capture_output=True, text=True, errors="replace").stderr
        for file in results.rglob("*.xml"):
            for case in xml.parse(file).getroot().iter("testcase"):
                if case.find("failure") is None and case.find("error") is None:
                    passed += 1
                else:
                    failed.append(case.get("name"))
    return passed, failed, output


def run(part):
    suites, plants = PLANTS[part]
    broken = False
    for name, changes in plants:
        kept = {file: pathlib.Path(file).read_text() for file, _, _ in changes}
        for file, text in changed(changes).items():
            pathlib.Path(file).write_text(text)
        passed, failed, output = ran(suites)
        for file, text in kept.items():
            pathlib.Path(file).write_text(text)

        if passed + len(failed) == 0:
            errors = [line for line in output.splitlines() if line.startswith("e: ")] or output.splitlines()[-8:]
            print(f"PLANT {name} -> DOES NOT BUILD, OR RAN TOO LONG\n" + "\n".join(errors[:8]), flush=True)
            broken = True
            continue
        verdict = f"caught, {len(failed)} of {passed + len(failed)} failed: {'; '.join(failed[:3])}" if failed else f"lived, {passed} passed"
        print(f"PLANT {name} -> {verdict}", flush=True)
        broken |= not changes and bool(failed)
    sys.exit(broken)


if __name__ == "__main__":
    if sys.argv[1] == "check":
        for part, (_, plants) in PLANTS.items():
            for name, changes in plants:
                changed(changes)
            print(part, len(plants) - 1)
    else:
        run(sys.argv[1])
