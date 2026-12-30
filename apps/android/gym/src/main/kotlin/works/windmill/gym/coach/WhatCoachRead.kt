package works.windmill.gym.coach

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.state.UnreadPage
import works.windmill.design.theme.Space
import works.windmill.gym.R

// What an answer rests on, step by step, over the conversation.
@Composable
internal fun WhatCoachRead(isOpen: Boolean, steps: Read<List<ReadStep>>, place: TalkPlace<*>, onClose: () -> Unit) {
    val dates = place.dates

    BottomSheet(isOpen, onClose) {
        SheetHead(stringResource(R.string.what_coach_read))

        when (steps) {
            Read.Waiting -> Unit
            Read.Unread -> UnreadPage(stringResource(place.words.notRead), place.work::readAgain)
            is Read.Told -> LazyColumn(Modifier.navigationBarsPadding(), contentPadding = PaddingValues(horizontal = Space.close)) {
                item { SectionHead(stringResource(R.string.used_in_order), voice = HeadVoice.Quiet) }
                items(steps.value) { ListRow(RowWords(it.title(), it.detail(dates)), voice = RowVoice.Body, place = RowPlace.Bare) }
                item {
                    Text(
                        stringResource(R.string.read_twice_counts_once),
                        Modifier.padding(horizontal = Space.side, vertical = Space.line),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }
    }
}
