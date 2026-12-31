from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=9)
EVENTS = Cargo("-p device_android --lib", "packages/device")

SOURCES = "apps/android/app/src/main/kotlin/works/windmill/app"
KEEPER = f"{SOURCES}/account/RestoreKeyKeeper.kt"
ACCOUNT = f"{SOURCES}/account/AccountKeeper.kt"
SIGN_IN = f"{SOURCES}/account/SignInKeeper.kt"
APPLICATION = f"{SOURCES}/WindmillApplication.kt"
ROOMS = f"{SOURCES}/Windmill.kt"
GOOGLE = "apps/android/system/src/main/kotlin/works/windmill/system/CredentialManagerKeys.kt"
WORDS = "packages/device/crates/android/src/events.rs"


def walk(words):
    return APP.only(f"RestoreKeyKeeperTest.{words}")


def asked(words):
    return APP.only(f"CredentialManagerKeysTest.{words}")


NEXT_PHONE = walk("a phone keeps a key for whoever signs in, and their next phone opens signed in by it")
SHEET = walk("whoever begins to sign in while the key opens the account is done as it is open")
TURNS_BACK = walk("whoever has begun to sign in goes on, and the key opens the account once they turn back")
COMES_BACK = walk("a key that cannot answer yet is asked again as its person comes back, and lets them in then")
STAYS = walk("whoever stays where they are is let in a while later by itself, which is tried once")
QUICKER = walk("whoever is quicker by hand stays, and the session that the key opened is ended")
AT_ONCE = walk("whoever signs in by hand in the moment that the key opens the account stays by hand")
PAUSED = walk("nobody is told to sign in again while the key from the last phone may let them in")
HELD = walk("a key that is still let go of is gone before its person's new one is made")
LATE = walk("a key that is ready after its person has left is kept nowhere, and let go of")
NETWORK = walk("a key that found no service is made again as the network comes back, and one that was turned away waits for a start")
AGAIN = walk("a key that is not let go of is let go of the next time, and then no more")
SHUT = walk("a phone that cannot read whose sessions it keeps leaves its key alone")

MADE = asked("a key is asked for as it is wished, and kept in the cloud too")
NO_LOCK = asked("a key that has no backup or no lock to be kept by goes from phone to phone alone")
FAILS = asked("no other failure asks for a key twice, and only what Google's services could not do is a fault")
WITHOUT = asked("a phone without a key or without Google's services signs nothing and has nothing to forget")
UNREADY = asked("services that have yet to fetch what they need cannot say yet whether a key is here, which is no fault")

SWITCH_OFF = APP.only("WindmillApplicationTest.a build that keeps no key has nobody who asks Google's services or ours for one")
SWITCH_ON = APP.only("WindmillApplicationTest.a build that keeps a key takes it to our service as its person signs in, and again as the network comes back")

COPIED = APP.only("WindmillApplicationTest.a phone set up from another one asks for its key again each time the app comes back")

SAID = EVENTS.only("a_restore_key_is_told_as_it_is_kept_as_it_answers_and_as_its_door_fails")


def planted(name, file, now, then, named):
    return Mistake(name, ((file, now, then),), named, (APP,))


def said(name, now, then):
    return Mistake(name, ((WORDS, now, then),), SAID, (EVENTS,))


MISTAKES = [
    # One thing at a time, and what the page hears of it.
    planted("whoever looks meanwhile is not heard", KEEPER, "Channel<Unit>(Channel.CONFLATED)", "Channel<Unit>(Channel.RENDEZVOUS)", HELD),
    planted("each look has a task of its own", KEEPER, "                goOn()\n                endHope()", "                scope.launch {\n                    goOn()\n                    endHope()\n                }", HELD),
    planted("the key may open for as long as it takes", KEEPER, "            delay(longestHope)\n            endHope()", "            delay(longestHope)", QUICKER),
    planted("the key may still open once it has answered", KEEPER, "                goOn()\n                endHope()", "                goOn()", PAUSED),
    planted("a key never may open", KEEPER, "mutableStateOf(true)", "mutableStateOf(false)", PAUSED),
    planted("a phone that cannot read its sessions has none", KEEPER, "vault.sessions()?.map(Session::account)", "vault.sessions().orEmpty().map(Session::account)", SHUT),
    # A key that cannot answer yet.
    planted("the key is not asked again as its person comes back", KEEPER, "        if (isAwaited) look()", "        if (isUnreached) look()", COMES_BACK),
    planted("a start without a key says that it was too early", KEEPER, "isUndecided = signing == KeySigning.NotYet", "isUndecided = signing !is KeySigning.Signed", STAYS),
    planted("every asking that comes too early is told of", KEEPER, "if (mayOpen && isUndecided) tell(", "if (isUndecided) tell(", COMES_BACK),
    planted("whoever stays is never asked for by itself", KEEPER, "            delay(beforeAnotherTry)\n            askAgain()\n", "            delay(beforeAnotherTry)\n", STAYS),
    planted("whoever stays is asked for again and again", KEEPER, "        hasTriedLater = true\n", "", STAYS),
    planted("the key comes in under whoever signs in by hand", SIGN_IN, ".first { isInTheWay -> !isInTheWay }", ".first()", TURNS_BACK),
    planted("services that are not ready are a fault", GOOGLE, 'contains("API_UNAVAILABLE")', 'contains("API UNAVAILABLE")', UNREADY),
    # The three tasks.
    planted("a key that stays with Google counts as let go of", KEEPER, "if (!keys.forget()) return", "keys.forget()", AGAIN),
    planted("a key that was let go of is let go of at every look", KEEPER, "phone.tell(lane.ask { it.keyLetGo(credentials) })", "phone.tell(lane.ask { it.keyTask(credentials) }.turn)", AGAIN),
    planted("a key that our service never took is told of", KEEPER, "if (failure == null) tell(", "if (failure != ApiFailure.TRANSPORT) tell(", NETWORK),
    planted("every key is told of as one in the cloud", KEEPER, "AppEvent.RestoreKeyKept(made.isInCloud)", "AppEvent.RestoreKeyKept(isInCloud = true)", NEXT_PHONE),
    planted("a door that is over opens nothing", KEEPER, "        signIn.signInByKey(door)\n", "", NEXT_PHONE),
    planted("the network that comes back makes no key", KEEPER, "if (failure == ApiFailure.TRANSPORT) isUnreached = true", "if (failure == ApiFailure.DECODE) isUnreached = true", NETWORK),
    planted("a key that was turned away is made at every network", KEEPER, "if (failure == ApiFailure.TRANSPORT) isUnreached = true", "if (failure != null) isUnreached = true", NETWORK),
    planted("a phone that was without a network once stays so", KEEPER, "    private suspend fun goOn() {\n        isUnreached = false\n", "    private suspend fun goOn() {\n", NETWORK),
    # Two who come in at once.
    planted("the key comes in beside whoever signs in by hand", ACCOUNT, "    suspend fun signIn(door: RestoreDoor): Boolean {\n        val begun = entering.withLock {", "    suspend fun signIn(door: RestoreDoor): Boolean {\n        val begun = Mutex().withLock {", AT_ONCE),
    planted("the key comes in over whoever was quicker", ACCOUNT, "vault.sessions().orEmpty().map(Session::account)\n            val ended", "emptyList<String>()\n            val ended", QUICKER),
    planted("a session that nobody wants is left open", ACCOUNT, "                    scope.launch { doors.end(unwanted) }\n", "                    unwanted.token.length\n", QUICKER),
    planted("the key counts as a sign-in by mail", ACCOUNT, "SignInDoor.RESTORE_KEY", "SignInDoor.EMAIL", NEXT_PHONE),
    planted("the sheet stays up over whom the key let in", SIGN_IN, "(isOffering || standing?.isOfSignIn == true)", "standing?.isOfSignIn == true", SHEET),
    # Google's services.
    planted("a key is first asked for without the cloud", GOOGLE, "made(request, isInCloud = true)", "made(request, isInCloud = false)", MADE),
    planted("a phone without a lock is asked for the cloud twice", GOOGLE, "        } catch (_: E2eeUnavailableException) {\n            made(request, isInCloud = false)", "        } catch (_: E2eeUnavailableException) {\n            made(request, isInCloud = true)", NO_LOCK),
    planted("every failure is tried once more", GOOGLE, "} catch (_: E2eeUnavailableException) {", "} catch (_: CreateCredentialException) {", FAILS),
    planted("a phone without Google's services is a fault", GOOGLE, "    } catch (_: CreateCredentialProviderConfigurationException) {\n        null\n", "", FAILS),
    planted("a phone that has no key is a fault", GOOGLE, "    } catch (_: NoCredentialException) {\n        KeySigning.Nothing\n", "", WITHOUT),
    planted("a phone without Google's services has a key to forget", GOOGLE, "    } catch (_: ClearCredentialUnsupportedException) {\n        true\n", "    } catch (_: ClearCredentialUnsupportedException) {\n        false\n", WITHOUT),
    planted("the account's state is cleared and the key stays", GOOGLE, "ClearCredentialStateRequest(ClearCredentialStateRequest.TYPE_CLEAR_RESTORE_CREDENTIAL)", "ClearCredentialStateRequest()", MADE),
    # What the application ties together.
    planted("the switch is not asked", APPLICATION, "if (BuildConfig.RESTORE_KEY) CredentialManagerKeys", "if (!BuildConfig.RESTORE_KEY) CredentialManagerKeys", SWITCH_OFF),
    planted("nobody looks after the key as the account rests", APPLICATION, "        restoreKey?.look()\n", "", SWITCH_ON),
    planted("the key does not hear of the network", APPLICATION, "        restoreKey?.hearNetworkBack()\n", "", SWITCH_ON),
    planted("nobody asks for the key again as the app comes back", APPLICATION, "                    restoreKey?.askAgain()\n", "", COPIED),
    planted("the menu says at once that syncing is paused", ROOMS, "account?.person?.isPaused == true && restoreKey?.mayOpen != true", "account?.person?.isPaused == true", PAUSED),
    # The words of the events.
    said("the two kinds of backup are swapped", 'if is_in_cloud { "cloud" } else { "none" }', 'if is_in_cloud { "none" } else { "cloud" }'),
    said("the key's door has the name of the event", '("POST", "/v1/auth", "auth_restore_key"),', '("POST", "/v1/auth", "auth_restore"),'),
]
