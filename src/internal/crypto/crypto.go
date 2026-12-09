// Package crypto holds credentials and secrets: argon2id passwords, random tokens and field
// encryption. Seal encrypts a field with AES-256-GCM (random nonce, authenticated); MAC is a keyed
// HMAC-SHA256, the blind index to look sealed values up and the stored form of short codes. Both
// keys derive from DB_KEY.
package crypto

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"strings"
	"sync"

	"golang.org/x/crypto/argon2"
)

var (
	aead   cipher.AEAD
	macKey []byte
)

func hmacOf(key, data []byte) []byte {
	m := hmac.New(sha256.New, key)
	m.Write(data)

	return m.Sum(nil)
}

// SetKey derives the field keys from DB_KEY; call it once at startup, before any field is touched.
func SetKey(secret string) {
	block, err := aes.NewCipher(hmacOf([]byte(secret), []byte("chatice field encryption")))
	if err != nil {
		panic(err)
	}
	if aead, err = cipher.NewGCM(block); err != nil {
		panic(err)
	}
	macKey = hmacOf([]byte(secret), []byte("chatice blind index"))
}

func keyed() {
	if aead == nil {
		panic("crypto.SetKey must run before fields are sealed")
	}
}

var b64 = base64.StdEncoding.WithPadding(base64.NoPadding)

// Seal encrypts a field: base64(nonce || ciphertext || tag).
func Seal(plain string) string {
	keyed()
	nonce := make([]byte, aead.NonceSize())
	rand.Read(nonce)

	return b64.EncodeToString(aead.Seal(nonce, nonce, []byte(plain), nil))
}

// Unseal decrypts a sealed field; it fails when tampered with or sealed under another key.
func Unseal(sealed string) (string, error) {
	keyed()
	raw, err := b64.DecodeString(sealed)
	if err != nil || len(raw) < aead.NonceSize() {
		return "", errors.New("not a sealed value")
	}
	plain, err := aead.Open(nil, raw[:aead.NonceSize()], raw[aead.NonceSize():], nil)
	if err != nil {
		return "", errors.New("cannot decrypt the value (tampered or wrong DB_KEY)")
	}

	return string(plain), nil
}

// MAC is the keyed hash (HMAC-SHA256, hex) of s.
func MAC(s string) string {
	keyed()

	return hex.EncodeToString(hmacOf(macKey, []byte(s)))
}

// argon2id with OWASP's minimum (19 MiB, 2 passes, 1 lane), stored in PHC format.
const (
	argonMemory = 19 * 1024
	argonTime   = 2
	argonLanes  = 1
)

func HashPassword(password string) string {
	salt := make([]byte, 16)
	rand.Read(salt)
	key := argon2.IDKey([]byte(password), salt, argonTime, argonMemory, argonLanes, 32)

	return fmt.Sprintf("$argon2id$v=19$m=%d,t=%d,p=%d$%s$%s", argonMemory, argonTime, argonLanes, b64.EncodeToString(salt), b64.EncodeToString(key))
}

func VerifyPassword(password, hash string) bool {
	parts := strings.Split(hash, "$")
	if len(parts) != 6 || parts[1] != "argon2id" {
		return false
	}
	var m, t uint32
	var p uint8
	if _, err := fmt.Sscanf(parts[3], "m=%d,t=%d,p=%d", &m, &t, &p); err != nil {
		return false
	}
	salt, err := b64.DecodeString(parts[4])
	if err != nil {
		return false
	}
	want, err := b64.DecodeString(parts[5])
	if err != nil {
		return false
	}

	return subtle.ConstantTimeCompare(argon2.IDKey([]byte(password), salt, t, m, p, uint32(len(want))), want) == 1
}

var dummy = sync.OnceValue(func() string { return HashPassword("dummy-password") })

// VerifyDummy burns the time of a real check, so unknown usernames do not show in timing.
func VerifyDummy(password string) { VerifyPassword(password, dummy()) }

// RandomCode is six random decimal digits, for codes people type.
func RandomCode() string {
	var b [4]byte
	rand.Read(b[:])

	return fmt.Sprintf("%06d", binary.LittleEndian.Uint32(b[:])%1_000_000)
}

// RandomToken is 256 random bits, hex encoded.
func RandomToken() string {
	b := make([]byte, 32)
	rand.Read(b)

	return hex.EncodeToString(b)
}

func SHA256Hex(s string) string {
	sum := sha256.Sum256([]byte(s))

	return hex.EncodeToString(sum[:])
}
