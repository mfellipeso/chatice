// Command chatice runs the household finance app: web, API, MCP and the Telegram bot.
//
//	chatice                     serve everything
//	chatice migrate [status|up|down]
//	chatice sql < patch.sql     run SQL with seal(x) and mac(x)
package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"

	"chatice/src/internal/config"
	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
)

func main() {
	if err := run(context.Background(), config.Load(), os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func run(ctx context.Context, cfg config.Config, args []string) error {
	if cfg.DBKey == "" {
		return errors.New("DB_KEY is not set: it encrypts the sensitive fields")
	}
	crypto.SetKey(cfg.DBKey)
	command := ""
	if len(args) > 0 {
		command = args[0]
	}
	switch command {
	case "migrate":
		return migrate(ctx, cfg.DBPath, args[1:])
	case "sql":
		return patch(cfg.DBPath, os.Stdin)
	}

	return fmt.Errorf("unknown command: %s", command)
}

func migrate(ctx context.Context, path string, args []string) error {
	db, err := database.Connect(path)
	if err != nil {
		return err
	}
	defer db.Close()
	p, err := database.Migrations(db)
	if err != nil {
		return err
	}
	action := "status"
	if len(args) > 0 {
		action = args[0]
	}
	switch action {
	case "up":
		_, err = p.Up(ctx)
	case "down":
		_, err = p.Down(ctx)
	case "status":
	default:
		return fmt.Errorf("unknown migrate command: %s", action)
	}
	if err != nil {
		return err
	}
	version, err := p.GetDBVersion(ctx)
	if err != nil {
		return err
	}
	fmt.Printf("%s: version %d of %d\n", path, version, len(p.ListSources()))

	return nil
}

func patch(path string, in io.Reader) error {
	sql, err := io.ReadAll(in)
	if err != nil {
		return err
	}
	db, err := database.Connect(path, database.SealFunctions)
	if err != nil {
		return err
	}
	defer db.Close()
	_, err = db.Exec(string(sql))

	return err
}
