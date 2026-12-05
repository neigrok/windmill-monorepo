# Gym equipment and loads

A movement keeps its stable identity across renames and history. Its base `exercise` record holds the
original equipment, which never changes. The account's `exerciseName` record, keyed by the movement's
id, holds its current equipment and its one-or-two-dumbbell count. For a seed it also holds the
account's name for the movement. A custom movement's name lives only on its `exercise`; an
`exerciseName` keyed by a custom movement holds only `equipment` and `loadCount`, and a name there is
refused. An edit writes only the registers that changed and never a null register.

Creating a custom one-dumbbell movement is one atomic gesture: the `exercise` create plus an
`exerciseName` keyed by the new id with exactly `{loadCount: 1}`. A two-dumbbell or non-dumbbell
movement writes the `exercise` alone. A seed rename over an override that holds only equipment or a
count writes only `name`.

Entered loads remain unchanged. Working-set volume is the positive load times repetitions times a
count: for a dumbbell movement, its resolved dumbbell count (the override, else the seed's default,
else two), and one for every other equipment, so a count left on another equipment is ignored. Goblet
squat, dumbbell row, suitcase carry and overhead triceps extension default to one dumbbell by their
stable ids, so renames cannot change their default. Bodyweight movements count only positive added
load. Estimates stay in the entered weight unit. History projections, workout
detail totals and finish receipts all take the account's catalogue for this interpretation.

Load interpretation lives in each surface's gym domain.
