package domain

import (
	"fmt"
	"time"
)

// ValidMonth checks a YYYY-MM month.
func ValidMonth(m string) error {
	if _, err := time.Parse("2006-01", m); err != nil || len(m) != 7 {
		return fmt.Errorf("invalid month: %s (use YYYY-MM)", m)
	}

	return nil
}

// MonthIndex is year * 12 + month, so months subtract like numbers.
func MonthIndex(m string) int64 {
	var year, month int64
	fmt.Sscanf(m, "%d-%d", &year, &month)

	return year*12 + month
}

// MonthName is the YYYY-MM of a month index.
func MonthName(i int64) string {
	return fmt.Sprintf("%04d-%02d", (i-1)/12, (i-1)%12+1)
}

// ShiftMonth moves a YYYY-MM month by n months.
func ShiftMonth(m string, n int64) string { return MonthName(MonthIndex(m) + n) }

// Today is the household's date: the server's local date.
func Today() string { return time.Now().Format(time.DateOnly) }

// ThisMonth is the household's month, YYYY-MM.
func ThisMonth() string { return Today()[:7] }
