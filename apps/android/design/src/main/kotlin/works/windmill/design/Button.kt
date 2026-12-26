package works.windmill.design

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.material3.ButtonDefaults

@Composable
fun TryButton(words: String, corner: Dp, ground: Color) {
    Button(onClick = {}, shape = RoundedCornerShape(corner), colors = ButtonDefaults.buttonColors(containerColor = ground)) {
        Text(words)
    }
}
