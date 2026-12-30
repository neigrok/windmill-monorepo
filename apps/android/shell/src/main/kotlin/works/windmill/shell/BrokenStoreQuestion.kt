package works.windmill.shell

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.core.StoreOnPhone
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog

private enum class Broken(val store: StoreOnPhone, @StringRes val title: Int, @StringRes val words: Int) {
    Roadmaps(StoreOnPhone.ROADMAP, R.string.broken_roadmaps, R.string.broken_store_words),
    Pages(StoreOnPhone.JOURNAL, R.string.broken_pages, R.string.broken_store_words),
    Training(StoreOnPhone.GYM, R.string.broken_training, R.string.broken_store_words),
    Settings(StoreOnPhone.PHONE, R.string.broken_settings, R.string.broken_settings_words),
}

// A file that no try opens. It is set aside by its person's word alone, who is told what that costs. Back leaves it.
@Composable
fun BrokenStoreQuestion(store: StoreOnPhone, onSetAside: () -> Unit, onLeave: () -> Unit) {
    val broken = Broken.entries.first { it.store == store }

    Dialog(
        title = stringResource(broken.title),
        yes = Answer(stringResource(R.string.set_broken_aside), act = onSetAside),
        onNo = onLeave,
        text = stringResource(broken.words),
        no = stringResource(R.string.leave_broken),
    )
}
