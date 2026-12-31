from dataclasses import replace

import fork_end_list
import rooms_list
import sweep_list
import touch_list

LISTS = {
    "fork-end": fork_end_list.MISTAKES,
    "sweep": sweep_list.MISTAKES,
    "touch": touch_list.MISTAKES,
    "rooms": rooms_list.MISTAKES,
}

MISTAKES = [replace(mistake, name=f"{name}: {mistake.name}") for name, mistakes in LISTS.items() for mistake in mistakes]
