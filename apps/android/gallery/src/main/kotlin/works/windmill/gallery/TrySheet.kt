package works.windmill.gallery

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.TryButton

@Composable
fun TrySheet(corner: Dp, ground: Color) {
    MaterialTheme {
        Surface {
            Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                TryButton("Save changes", corner, ground)
                TryButton("Änderungen speichern", corner, ground)
                TryButton("পরিবর্তনগুলি সংরক্ষণ করুন", corner, ground)
                val type = MaterialTheme.typography
                listOf(type.headlineMedium, type.titleLarge, type.titleMedium, type.bodyLarge, type.bodyMedium, type.labelLarge, type.labelSmall)
                    .forEach { Text("Hamburgefonstiv 0123456789, 82.5 kg", style = it) }
            }
        }
    }
}
