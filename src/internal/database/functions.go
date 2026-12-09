package database

import (
	"github.com/ncruces/go-sqlite3"

	"chatice/src/internal/crypto"
)

// SealFunctions adds seal(x) and mac(x) to SQL, for hand-written patches (chatice sql).
func SealFunctions(c *sqlite3.Conn) error {
	keyed := func(f func(string) string) sqlite3.ScalarFunction {
		return func(ctx sqlite3.Context, arg ...sqlite3.Value) {
			if arg[0].Type() == sqlite3.NULL {
				ctx.ResultNull()

				return
			}
			ctx.ResultText(f(arg[0].Text()))
		}
	}
	if err := c.CreateFunction("seal", 1, 0, keyed(crypto.Seal)); err != nil {
		return err
	}

	return c.CreateFunction("mac", 1, sqlite3.DETERMINISTIC, keyed(crypto.MAC))
}
