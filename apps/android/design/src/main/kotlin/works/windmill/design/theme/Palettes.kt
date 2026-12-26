package works.windmill.design.theme

import androidx.compose.ui.graphics.Color

// Figma's values, each as figma/look.tsv has it. LookTest names what is not, so a change begins in Figma and not here.
internal fun roomColours(palette: Palette, dark: Boolean): RoomColours = when (palette) {
    Palette.Shell -> if (dark) ShellByNight else ShellByDay
    Palette.Roadmap -> if (dark) RoadmapByNight else RoadmapByDay
    Palette.Journal -> if (dark) JournalByNight else JournalByDay
    Palette.Gym -> if (dark) GymByNight else GymByDay
}

internal fun sharedColours(dark: Boolean): SharedColours = if (dark) EveryRoomByNight else EveryRoomByDay

private val ShellByDay = RoomColours(
    surface = Color(0xFFF9F5EB),
    surfaceContainerLowest = Color(0xFFF2ECDD),
    surfaceContainerLow = Color(0xFFFFFFFF),
    surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFEDE5D3),
    onSurface = Color(0xFF211B13),
    onSurfaceVariant = Color(0xFF6F5F45),
    outline = Color(0xFF92805F),
    outlineVariant = Color(0xFFE5D9C0),
    primary = Color(0xFF9F5B38),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0x1A9F5B38),
    scrim = Color(0x73211B13),
    inverseSurface = Color(0xFF211B13),
    inverseOnSurface = Color(0xFFF9F5EB),
    inversePrimary = Color(0xFFD08A5E),
)

private val ShellByNight = RoomColours(
    surface = Color(0xFF0B0B0C),
    surfaceContainerLowest = Color(0xFF050506),
    surfaceContainerLow = Color(0xFF171719),
    surfaceContainer = Color(0xFF222224),
    surfaceContainerHigh = Color(0xFF222224),
    secondaryContainer = Color(0xFF2E2E32),
    onSurface = Color(0xFFF2F0EB),
    onSurfaceVariant = Color(0xFFB4B2AC),
    outline = Color(0xFF7E7C77),
    outlineVariant = Color(0xFF2E2E32),
    primary = Color(0xFFD08A5E),
    onPrimary = Color(0xFF1B1408),
    primaryContainer = Color(0x33D08A5E),
    scrim = Color(0xB8030304),
    inverseSurface = Color(0xFF2E2E32),
    inverseOnSurface = Color(0xFFF2F0EB),
    inversePrimary = Color(0xFFD08A5E),
)

private val RoadmapByDay = RoomColours(
    surface = Color(0xFFF9F5EB),
    surfaceContainerLowest = Color(0xFFF2ECDD),
    surfaceContainerLow = Color(0xFFFFFFFF),
    surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFEDE5D3),
    onSurface = Color(0xFF211B13),
    onSurfaceVariant = Color(0xFF6F5F45),
    outline = Color(0xFF92805F),
    outlineVariant = Color(0xFFE5D9C0),
    primary = Color(0xFF9D5330),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0x1A9D5330),
    scrim = Color(0x73211B13),
    inverseSurface = Color(0xFF211B13),
    inverseOnSurface = Color(0xFFF9F5EB),
    inversePrimary = Color(0xFFD08A5E),
)

private val RoadmapByNight = RoomColours(
    surface = Color(0xFF0B0B0C),
    surfaceContainerLowest = Color(0xFF050506),
    surfaceContainerLow = Color(0xFF171719),
    surfaceContainer = Color(0xFF222224),
    surfaceContainerHigh = Color(0xFF222224),
    secondaryContainer = Color(0xFF2E2E32),
    onSurface = Color(0xFFF2F0EB),
    onSurfaceVariant = Color(0xFFB4B2AC),
    outline = Color(0xFF7E7C77),
    outlineVariant = Color(0xFF2E2E32),
    primary = Color(0xFFD08A5E),
    onPrimary = Color(0xFF1B1408),
    primaryContainer = Color(0x33D08A5E),
    scrim = Color(0xB8030304),
    inverseSurface = Color(0xFF2E2E32),
    inverseOnSurface = Color(0xFFF2F0EB),
    inversePrimary = Color(0xFFD08A5E),
)

private val JournalByDay = RoomColours(
    surface = Color(0xFFF7F7F5),
    surfaceContainerLowest = Color(0xFFE9EAEC),
    surfaceContainerLow = Color(0xFFFFFFFF),
    surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFE9EAEC),
    onSurface = Color(0xFF161E28),
    onSurfaceVariant = Color(0xFF4E5968),
    outline = Color(0xFF5E6979),
    outlineVariant = Color(0xFFD8DBE0),
    primary = Color(0xFF90651C),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0x1A90651C),
    scrim = Color(0x73161E28),
    inverseSurface = Color(0xFF161E28),
    inverseOnSurface = Color(0xFFF7F7F5),
    inversePrimary = Color(0xFFE0B972),
)

private val JournalByNight = RoomColours(
    surface = Color(0xFF0B0E16),
    surfaceContainerLowest = Color(0xFF060910),
    surfaceContainerLow = Color(0xFF161921),
    surfaceContainer = Color(0xFF20232B),
    surfaceContainerHigh = Color(0xFF20232B),
    secondaryContainer = Color(0xFF2B2E38),
    onSurface = Color(0xFFF1F0EC),
    onSurfaceVariant = Color(0xFFB6B5B0),
    outline = Color(0xFF737476),
    outlineVariant = Color(0xFF2B2E38),
    primary = Color(0xFFE0B972),
    onPrimary = Color(0xFF1B1408),
    primaryContainer = Color(0x2EE0B972),
    scrim = Color(0xB803050A),
    inverseSurface = Color(0xFF2B2E38),
    inverseOnSurface = Color(0xFFF1F0EC),
    inversePrimary = Color(0xFFE0B972),
)

private val GymByDay = RoomColours(
    surface = Color(0xFFEBE7E3),
    surfaceContainerLowest = Color(0xFFDFDAD5),
    surfaceContainerLow = Color(0xFFF8F6F4),
    surfaceContainer = Color(0xFFF8F6F4),
    surfaceContainerHigh = Color(0xFFF8F6F4),
    secondaryContainer = Color(0xFFDFDAD5),
    onSurface = Color(0xFF1A1918),
    onSurfaceVariant = Color(0xFF4C4744),
    outline = Color(0xFF625C58),
    outlineVariant = Color(0xFFD0CAC5),
    primary = Color(0xFF106B5F),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0x1A106B5F),
    scrim = Color(0x731A1918),
    inverseSurface = Color(0xFF1A1918),
    inverseOnSurface = Color(0xFFEBE7E3),
    inversePrimary = Color(0xFF5FCDB4),
)

private val GymByNight = RoomColours(
    surface = Color(0xFF0B1111),
    surfaceContainerLowest = Color(0xFF060C0C),
    surfaceContainerLow = Color(0xFF161C1D),
    surfaceContainer = Color(0xFF202627),
    surfaceContainerHigh = Color(0xFF202627),
    secondaryContainer = Color(0xFF2A3133),
    onSurface = Color(0xFFF1F0EB),
    onSurfaceVariant = Color(0xFFB6B5AF),
    outline = Color(0xFF898E88),
    outlineVariant = Color(0xFF2A3133),
    primary = Color(0xFF5FCDB4),
    onPrimary = Color(0xFF1B1408),
    primaryContainer = Color(0x295FCDB4),
    scrim = Color(0xB8030606),
    inverseSurface = Color(0xFF2A3133),
    inverseOnSurface = Color(0xFFF1F0EB),
    inversePrimary = Color(0xFF5FCDB4),
)

private val EveryRoomByDay = SharedColours(
    error = Color(0xFFA62B2B),
    onError = Color(0xFFFFFFFF),
    own = OwnColours(
        done = Color(0xFF7D8C43),
        record = Color(0xFF6E5217),
        alarm = Color(0xFFA84E35),
    ),
)

private val EveryRoomByNight = SharedColours(
    error = Color(0xFFF26E60),
    onError = Color(0xFF1B1408),
    own = OwnColours(
        done = Color(0xFF9AA859),
        record = Color(0xFFD9B04C),
        alarm = Color(0xFFD08268),
    ),
)
