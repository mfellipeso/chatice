package database_test

import (
	"database/sql"
	"testing"

	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
)

func TestSQLCanSealAndMAC(t *testing.T) {
	crypto.SetKey("test key")
	db, err := database.Connect(":memory:", database.SealFunctions)
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	var sealed, mac string
	var none sql.NullString
	if err := db.QueryRow("SELECT seal('5511'), mac('5511'), seal(NULL)").Scan(&sealed, &mac, &none); err != nil {
		t.Fatal(err)
	}
	if plain, _ := crypto.Unseal(sealed); plain != "5511" || mac != crypto.MAC("5511") || none.Valid {
		t.Fatalf("%q %q %v", plain, mac, none)
	}
}
