// Package database opens the SQLite file and runs the embedded goose migrations.
package database

import (
	"context"
	"database/sql"
	"embed"
	"io/fs"

	"github.com/ncruces/go-sqlite3"
	"github.com/ncruces/go-sqlite3/driver"
	"github.com/pressly/goose/v3"
)

//go:embed migrations/*.sql
var embedded embed.FS

// Connect opens path (":memory:" for a private in-memory database); setup runs on the connection.
func Connect(path string, setup ...func(*sqlite3.Conn) error) (*sql.DB, error) {
	db, err := driver.Open("file:"+path+"?_pragma=foreign_keys(1)&_pragma=busy_timeout(5000)", func(c *sqlite3.Conn) error {
		for _, f := range setup {
			if err := f(c); err != nil {
				return err
			}
		}

		return nil
	})
	if err != nil {
		return nil, err
	}
	// ponytail: one connection, a global lock; fine for a two-person household, pool if it ever matters.
	db.SetMaxOpenConns(1)

	return db, db.Ping()
}

// Open connects and migrates to the latest version.
func Open(ctx context.Context, path string) (*sql.DB, error) {
	db, err := Connect(path)
	if err != nil {
		return nil, err
	}
	p, err := Migrations(db)
	if err == nil {
		_, err = p.Up(ctx)
	}
	if err != nil {
		db.Close()

		return nil, err
	}

	return db, nil
}

// Migrations is the goose provider over the embedded migrations.
func Migrations(db *sql.DB) (*goose.Provider, error) {
	dir, err := fs.Sub(embedded, "migrations")
	if err != nil {
		return nil, err
	}

	return goose.NewProvider(goose.DialectSQLite3, db, dir)
}
