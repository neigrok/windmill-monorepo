from dataclasses import replace

import beside_list
import coach_list

LISTS = {
    "beside": beside_list.MISTAKES,
    "coach": coach_list.MISTAKES,
}

MISTAKES = [replace(mistake, name=f"{name}: {mistake.name}") for name, mistakes in LISTS.items() for mistake in mistakes]
