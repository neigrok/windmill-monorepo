package works.windmill.app

import works.windmill.core.Appearance as KeptAppearance
import works.windmill.core.Opening as KeptOpening
import works.windmill.core.Room as KeptRoom
import works.windmill.shell.Appearance
import works.windmill.shell.Room

// What the app remembers of itself, in the phone's own file.
class PhoneMemory(private val phone: PhoneDevice) : Memory {
    private val lane = phone.Lane()

    override suspend fun read(): Opening {
        val shell = lane.ask { it.shell() }
        phone.tell(shell.turn)

        val page = when (val opening = shell.opening) {
            KeptOpening.Introduction -> Page.Introduction
            KeptOpening.WhereToStart -> Page.WhereToStart
            is KeptOpening.InRoom -> Page.InRoom(room(opening.room))
        }
        return Opening(page, appearance(shell.appearance))
    }

    override suspend fun keepIntroductionSeen() = phone.tell(lane.ask { it.keepIntroductionSeen() })

    override suspend fun keepAppearance(appearance: Appearance) {
        val kept = when (appearance) {
            Appearance.System -> KeptAppearance.SYSTEM
            Appearance.Light -> KeptAppearance.LIGHT
            Appearance.Dark -> KeptAppearance.DARK
        }
        phone.tell(lane.ask { it.keepAppearance(kept) })
    }

    override suspend fun keepLastRoom(room: Room) {
        val kept = when (room) {
            Room.Journal -> KeptRoom.JOURNAL
            Room.Gym -> KeptRoom.GYM
            Room.Roadmap -> KeptRoom.ROADMAP
        }
        phone.tell(lane.ask { it.keepLastRoom(kept) })
    }

    private fun room(kept: KeptRoom): Room = when (kept) {
        KeptRoom.JOURNAL -> Room.Journal
        KeptRoom.GYM -> Room.Gym
        KeptRoom.ROADMAP -> Room.Roadmap
    }

    private fun appearance(kept: KeptAppearance): Appearance = when (kept) {
        KeptAppearance.SYSTEM -> Appearance.System
        KeptAppearance.LIGHT -> Appearance.Light
        KeptAppearance.DARK -> Appearance.Dark
    }
}
