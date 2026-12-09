package domain

import "testing"

func TestPhoneNormalization(t *testing.T) {
	for raw, want := range map[string]string{
		"+55 (11) 98765-4321": "5511987654321",
		// Brazilian numbers typed without the country code (DDD + number) get it.
		"(88) 98765-4321": "5588987654321",
		"88 3456-7890":    "558834567890",
		"+1 555 123 4567": "15551234567",
		// Brazilian mobiles typed without the 9th digit get it.
		"+55 88 8765-4321": "5588987654321",
		"(88) 8765-4321":   "5588987654321",
	} {
		if got := NormalizePhone(raw); got != want {
			t.Errorf("NormalizePhone(%q) = %s, want %s", raw, got, want)
		}
	}
	for digits, want := range map[string]string{
		"5511987654321": "551187654321",
		"551187654321":  "551187654321",
		// Landlines and foreign numbers are left alone.
		"551133334444": "551133334444",
		"15551234567":  "15551234567",
	} {
		if got := PhoneKey(digits); got != want {
			t.Errorf("PhoneKey(%s) = %s, want %s", digits, got, want)
		}
	}
}
