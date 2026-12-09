// Command chatice runs the household finance app: web, API, MCP and the Telegram bot. The AI and
// the bot token are set by the admin in the app (sealed in the database), not in the environment.
//
//	chatice [serve]             serve the web app, API, MCP and the Telegram bot
//	chatice chat <username>     talk to the agent from the terminal as that user
//	chatice migrate [status|up|down]
//	chatice sql < patch.sql     run SQL with seal(x) and mac(x)
package main

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"slices"
	"syscall"
	"time"

	"chatice/src/internal/agent"
	"chatice/src/internal/chat"
	"chatice/src/internal/config"
	"chatice/src/internal/crypto"
	"chatice/src/internal/database"
	"chatice/src/internal/domain"
	"chatice/src/internal/handler"
	"chatice/src/internal/logging"
	"chatice/src/internal/repository"
	"chatice/src/internal/service"
	"chatice/src/internal/telegram"
	"chatice/src/internal/web"
)

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := run(ctx, config.Load(), os.Args[1:]); err != nil {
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
	case "", "serve":
		return serve(ctx, cfg)
	case "migrate":
		return migrate(ctx, cfg.DBPath, args[1:])
	case "sql":
		return patch(cfg.DBPath, os.Stdin)
	case "chat":
		if len(args) != 2 {
			return errors.New("usage: chatice chat <username>")
		}

		return talk(ctx, cfg, args[1])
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

// talk talks to the agent from the terminal as a household user, one message per line.
func talk(ctx context.Context, cfg config.Config, username string) error {
	defer logging.Init(cfg.LogDir, cfg.Env).Close()
	db, err := database.Open(ctx, cfg.DBPath)
	if err != nil {
		return err
	}
	defer db.Close()
	users, err := repository.NewAccounts(db).Users(ctx)
	if err != nil {
		return err
	}
	i := slices.IndexFunc(users, func(u domain.User) bool { return u.Username == username })
	if i < 0 {
		return fmt.Errorf("no user named %s", username)
	}
	household := service.NewHousehold(repository.NewHousehold(db))
	a := agent.New(service.NewTools(household), service.NewMemory(repository.NewMemory(db)), nil)
	settings := service.NewSettings(repository.NewSettings(db))
	if err := useSavedAI(ctx, settings, a); err != nil {
		return err
	}
	lines := bufio.NewScanner(os.Stdin)
	for lines.Scan() {
		turn, err := a.Handle(ctx, agent.Request{Chat: "cli", Sender: users[i], Text: lines.Text()})
		if err != nil {
			fmt.Println("!", err)

			continue
		}
		fmt.Println(">", turn.Reply)
	}

	return lines.Err()
}

// useSavedAI points the agent at the AI the admin set, if any.
func useSavedAI(ctx context.Context, settings *service.Settings, a *agent.Agent) error {
	ais, err := settings.AIs(ctx)
	if err != nil {
		return err
	}
	ai, ok := ais.Current()
	if !ok {
		return nil
	}
	m, err := agent.Connect(ai)
	if err != nil {
		return err
	}
	a.Use(m)

	return nil
}

// serve runs the web app, API and MCP, and the Telegram bot once the admin set its token,
// until ctx ends.
func serve(ctx context.Context, cfg config.Config) error {
	defer logging.Init(cfg.LogDir, cfg.Env).Close()
	db, err := database.Open(ctx, cfg.DBPath)
	if err != nil {
		return err
	}
	defer db.Close()
	accounts := service.NewAccounts(repository.NewAccounts(db))
	settings := service.NewSettings(repository.NewSettings(db))
	tools := service.NewTools(service.NewHousehold(repository.NewHousehold(db)))
	a := agent.New(tools, service.NewMemory(repository.NewMemory(db)), nil)
	if err := useSavedAI(ctx, settings, a); err != nil {
		slog.ErrorContext(ctx, "saved AI unusable", "error", err.Error())
	}
	c := chat.New(a, accounts, cfg.AllowedChats)
	bot := telegram.NewChannel(ctx, c, accounts, cfg.DefaultLocale)
	saved, err := settings.Telegram(ctx)
	if err != nil {
		return err
	}
	if !saved.Off {
		bot.Start(saved.Token)
	}
	checkAI := func(ctx context.Context, ai domain.AI) error {
		m, err := agent.Connect(ai)
		if err != nil {
			return err
		}

		return agent.Check(ctx, m)
	}
	useAI := func(ai domain.AI) error {
		m, err := agent.Connect(ai)
		if err == nil {
			a.Use(m)
		}

		return err
	}
	srv := &http.Server{Addr: cfg.Bind, ReadHeaderTimeout: 10 * time.Second, Handler: handler.New(handler.Deps{
		Accounts: accounts, OAuth: service.NewOAuth(repository.NewOAuth(db)), Tools: tools, Chat: c, Settings: settings,
		CheckAI: checkAI, UseAI: useAI, UseTelegram: bot.Use, PublicURL: cfg.PublicURL, App: web.Dist(),
	})}
	go func() {
		<-ctx.Done()
		shutdown, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		srv.Shutdown(shutdown)
	}()
	slog.InfoContext(ctx, "listening", "bind", cfg.Bind, "public_url", cfg.PublicURL, "telegram", saved.Token != "" && !saved.Off)
	if err := srv.ListenAndServe(); !errors.Is(err, http.ErrServerClosed) {
		return err
	}

	return nil
}
