package works.windmill.app;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.SystemClock;
import androidx.credentials.ClearCredentialStateRequest;
import androidx.credentials.CreateCredentialResponse;
import androidx.credentials.CreateRestoreCredentialRequest;
import androidx.credentials.CreateRestoreCredentialResponse;
import androidx.credentials.CredentialManager;
import androidx.credentials.CredentialManagerCallback;
import androidx.credentials.GetCredentialRequest;
import androidx.credentials.GetCredentialResponse;
import androidx.credentials.GetRestoreCredentialOption;
import androidx.credentials.RestoreCredential;
import androidx.credentials.exceptions.ClearCredentialException;
import androidx.credentials.exceptions.CreateCredentialException;
import androidx.credentials.exceptions.GetCredentialException;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import org.json.JSONObject;

// Asks Google's services for one thing at a start and leaves their answer, word for word, in a file for the script.
public final class Probe extends Activity {
    private static final String DOMAIN = "windmill.works";
    // Spelled as our service mints them: 32 bytes, without padding.
    private static final String ACCOUNT = "am9obi1kb2UtMTIzNDU2Nzg";
    private final Executor executor = Executors.newSingleThreadExecutor();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        ask(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        ask(intent);
    }

    private void ask(Intent intent) {
        String what = intent.getStringExtra("do");
        String name = intent.getStringExtra("name");
        String challenge = intent.getStringExtra("challenge");
        if (what == null || name == null) return;

        CredentialManager manager = CredentialManager.create(getApplicationContext());
        long began = SystemClock.elapsedRealtime();
        try {
            switch (what) {
                case "create" -> manager.createCredentialAsync(
                        getApplicationContext(),
                        new CreateRestoreCredentialRequest(creation(challenge), intent.getBooleanExtra("cloud", false)),
                        null,
                        executor,
                        new Heard<CreateCredentialResponse, CreateCredentialException>(name, began) {
                            @Override
                            String text(CreateCredentialResponse answer) {
                                return ((CreateRestoreCredentialResponse) answer).getResponseJson();
                            }
                        });
                case "get" -> manager.getCredentialAsync(
                        getApplicationContext(),
                        new GetCredentialRequest(Collections.singletonList(new GetRestoreCredentialOption(request(challenge)))),
                        null,
                        executor,
                        new Heard<GetCredentialResponse, GetCredentialException>(name, began) {
                            @Override
                            String text(GetCredentialResponse answer) {
                                return ((RestoreCredential) answer.getCredential()).getAuthenticationResponseJson();
                            }
                        });
                case "clear" -> manager.clearCredentialStateAsync(
                        new ClearCredentialStateRequest(ClearCredentialStateRequest.TYPE_CLEAR_RESTORE_CREDENTIAL),
                        null,
                        executor,
                        new Heard<Void, ClearCredentialException>(name, began) {
                            @Override
                            String text(Void answer) {
                                return "\"cleared\"";
                            }
                        });
                default -> throw new IllegalArgumentException(what);
            }
        } catch (Exception thrown) {
            leave(name, began, "threw " + thrown, null);
        }
    }

    private static String creation(String challenge) {
        return "{\"challenge\":\"" + challenge + "\",\"rp\":{\"name\":\"Windmill\",\"id\":\"" + DOMAIN + "\"},"
                + "\"user\":{\"id\":\"" + ACCOUNT + "\",\"name\":\"John Doe\",\"displayName\":\"John Doe\"},"
                + "\"pubKeyCredParams\":[{\"type\":\"public-key\",\"alg\":-7}],\"attestation\":\"none\","
                + "\"authenticatorSelection\":{\"requireResidentKey\":true,\"residentKey\":\"required\","
                + "\"userVerification\":\"discouraged\"}}";
    }

    private static String request(String challenge) {
        return "{\"challenge\":\"" + challenge + "\",\"allowCredentials\":[],\"rpId\":\"" + DOMAIN
                + "\",\"userVerification\":\"discouraged\"}";
    }

    private void leave(String name, long began, String ended, String answer) {
        try {
            JSONObject told = new JSONObject();
            told.put("took", SystemClock.elapsedRealtime() - began);
            told.put("ended", ended);
            told.put("answer", answer);
            File whole = new File(getFilesDir(), name + ".part");
            try (FileOutputStream out = new FileOutputStream(whole)) {
                out.write(told.toString().getBytes(StandardCharsets.UTF_8));
            }
            if (!whole.renameTo(new File(getFilesDir(), name + ".json"))) throw new IllegalStateException(name);
        } catch (Exception thrown) {
            throw new IllegalStateException(thrown);
        }
    }

    private abstract class Heard<T, E extends Exception> implements CredentialManagerCallback<T, E> {
        private final String name;
        private final long began;

        Heard(String name, long began) {
            this.name = name;
            this.began = began;
        }

        abstract String text(T answer);

        @Override
        public void onResult(T answer) {
            leave(name, began, "ok", text(answer));
        }

        @Override
        public void onError(E error) {
            leave(name, began, error.getClass().getName() + ": " + error.getMessage(), null);
        }
    }
}
