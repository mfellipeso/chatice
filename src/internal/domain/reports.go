package domain

// Deleted answers a delete.
type Deleted struct {
	Deleted int64 `json:"deleted"`
}

// Overview is one month at a glance: money in, where it goes, what is due when.
type Overview struct {
	Month string `json:"month"`
	// Today is the day of the month when Month is the current one.
	Today   *int        `json:"today"`
	Income  MoneyIn     `json:"income"`
	Out     MoneyOut    `json:"out"`
	PaidOut float64     `json:"paid_out"`
	Spare   float64     `json:"spare"`
	Agenda  []Due       `json:"agenda"`
	Cards   []CardBill  `json:"cards"`
	Pots    []Row       `json:"pots"`
	History []MonthFlow `json:"history"`
}

type MoneyIn struct {
	Expected float64 `json:"expected"`
	Deposits float64 `json:"deposits"`
	MoneyIn  float64 `json:"money_in"`
	Received float64 `json:"received"`
}

type MoneyOut struct {
	Cards   float64 `json:"cards"`
	Bills   float64 `json:"bills"`
	Fixed   float64 `json:"fixed"`
	Spend   float64 `json:"spend"`
	Savings float64 `json:"savings"`
	Total   float64 `json:"total"`
}

// Due is a day on the month's agenda: a payday, fixed bill, bill or card bill.
type Due struct {
	Day    int64   `json:"day"`
	Kind   string  `json:"kind"` // income, fixed, bill, card
	Name   string  `json:"name"`
	Amount float64 `json:"amount"`
	Status string  `json:"status"` // paid, late, open; received, to_receive
	ID     int64   `json:"id"`
}

type CardBill struct {
	ID         int64    `json:"id"`
	Name       string   `json:"name"`
	Last4      *string  `json:"last4"`
	ClosingDay *int64   `json:"closing_day"`
	DueDay     *int64   `json:"due_day"`
	Limit      *float64 `json:"limit"`
	Bill       float64  `json:"bill"`
	Used       float64  `json:"used"`
}

type MonthFlow struct {
	Month    string  `json:"month"`
	MoneyIn  float64 `json:"money_in"`
	MoneyOut float64 `json:"money_out"`
}

// Balance is a month's money in (incomes marked received + deposits) minus what left.
type Balance struct {
	Month          string  `json:"month"`
	IncomeReceived float64 `json:"income_received"`
	ToReceive      float64 `json:"to_receive"`
	Deposits       float64 `json:"deposits"`
	MoneyIn        float64 `json:"money_in"`
	Spent          float64 `json:"spent"`
	Balance        float64 `json:"balance"`
}

// Report is a month's totals by category and the income-proportional split of shared expenses.
type Report struct {
	Month       string          `json:"month"`
	Total       float64         `json:"total"`
	SharedTotal float64         `json:"shared_total"`
	ByCategory  []CategoryTotal `json:"by_category"`
	Split       []Share         `json:"split"`
}

type CategoryTotal struct {
	Category string  `json:"category"`
	Total    float64 `json:"total"`
}

type Share struct {
	Person    string  `json:"person"`
	Income    float64 `json:"income"`
	Share     float64 `json:"share"`
	ShouldPay float64 `json:"should_pay"`
	Paid      float64 `json:"paid"`
	Balance   float64 `json:"balance"`
}
