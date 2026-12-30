package plugin

// OpenGlossa's own Google sign-in client, so that signing in to Google Drive is one button. It is set when a release is built
// (-ldflags -X, from the build's GLOSSA_GOOGLE_CLIENT_ID and _SECRET secrets) and is never written in the source: Google's rules say not
// to commit it. A build without it (your own, or a fork's) asks for the person's own client, as before.
//
// Google treats an installed app's secret as not confidential (it can be read out of any copy of the app); PKCE and the
// sign-in's return to this computer are what protect the sign-in.
var (
	GoogleClientID     string
	GoogleClientSecret string
)

const (
	googleAuthURL    = "https://accounts.google.com/o/oauth2/v2/auth"
	googleTokenURL   = "https://oauth2.googleapis.com/token"
	googleRevokeURL  = "https://oauth2.googleapis.com/revoke"
	googleDriveScope = "https://www.googleapis.com/auth/drive.file"
)

// oauthClient is a client id with its secret.
type oauthClient struct{ ID, Secret string }

// sharedClient is OpenGlossa's own client for this plugin, or nil. Only the Google Drive sync that comes with OpenGlossa gets
// it, and only while it signs in at Google, asking for nothing but the files OpenGlossa itself makes.
func sharedClient(e entry) *oauthClient {
	d := e.Manifest.OAuth
	if GoogleClientID == "" || !e.State.BuiltIn || e.Manifest.ID != "googledrive" || d == nil {
		return nil
	}
	if d.AuthURL != googleAuthURL || d.TokenURL != googleTokenURL || (d.RevokeURL != "" && d.RevokeURL != googleRevokeURL) ||
		len(d.Scopes) != 1 || d.Scopes[0] != googleDriveScope {
		return nil
	}
	return &oauthClient{GoogleClientID, GoogleClientSecret}
}
