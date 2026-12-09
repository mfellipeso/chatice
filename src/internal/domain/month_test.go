package domain

import "testing"

func TestMonthMustBeYearDashMonth(t *testing.T) {
	for m, ok := range map[string]bool{"2026-12": true, "2026-13": false, "2026-1": false, "26-12-01": false} {
		if (ValidMonth(m) == nil) != ok {
			t.Errorf("%s valid=%v", m, !ok)
		}
	}
}

func TestMonthIndexRoundTrips(t *testing.T) {
	if MonthName(MonthIndex("2020-01")-1) != "2019-12" || MonthName(MonthIndex("2020-12")) != "2020-12" || ShiftMonth("2020-03", -5) != "2019-10" {
		t.Fatal("month arithmetic")
	}
}

func TestMoney(t *testing.T) {
	if Cents(23.9) != 2390 || Cents(0.1+0.2) != 30 || BRL(3334) != 33.34 {
		t.Fatal("money conversion")
	}
}
