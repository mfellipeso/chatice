package crypto

import "testing"

func init() { SetKey("test key") }

func TestSealRoundTripsWithAFreshNonce(t *testing.T) {
	a, b := Seal("5511987654321"), Seal("5511987654321")
	if a == b {
		t.Fatal("same ciphertext twice")
	}
	if got, err := Unseal(a); err != nil || got != "5511987654321" {
		t.Fatalf("%q %v", got, err)
	}
}

func TestUnsealRejectsTamperingJunkAndOtherKeys(t *testing.T) {
	s := []byte(Seal("secret"))
	s[20] ^= 'A' ^ 'B'
	sealed := Seal("secret")
	SetKey("another key")
	_, other := Unseal(sealed)
	SetKey("test key")
	if other == nil {
		t.Fatal("opened under another key")
	}
	for _, bad := range []string{string(s), "", "!!", "AAAA"} {
		if _, err := Unseal(bad); err == nil {
			t.Fatalf("accepted %q", bad)
		}
	}
}

func TestMACIsDeterministicAndKeyed(t *testing.T) {
	a := MAC("5511")
	if a != MAC("5511") || a == MAC("5512") || a == SHA256Hex("5511") || len(a) != 64 {
		t.Fatal("mac is not a keyed, deterministic hash")
	}
}

func TestPasswords(t *testing.T) {
	h := HashPassword("s3cret")
	if h == HashPassword("s3cret") {
		t.Fatal("hash is not salted")
	}
	if !VerifyPassword("s3cret", h) || VerifyPassword("other", h) || VerifyPassword("s3cret", "garbage") {
		t.Fatal("password check")
	}
}

func TestCodesAndTokens(t *testing.T) {
	if c := RandomCode(); len(c) != 6 {
		t.Fatal(c)
	}
	if a, b := RandomToken(), RandomToken(); len(a) != 64 || a == b {
		t.Fatal(a, b)
	}
}
