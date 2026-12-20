# Data sources

Fetched from abuhuraira.org's public Next.js API routes (observed 2026-12-20).
The app's defaults point at these; both are replaceable in Settings.

## `GET https://abuhuraira.org/api/prayers-cached` — iqamah table

Array of store objects; the app selects by `storeId` (default `muslimoon`, the
only entry observed).

```json
[
  {
    "id": "muslimoon",
    "storeId": "muslimoon",
    "fajrAthan": "6:30 AM",
    "fajrIqamah": "6:45 AM",
    "dhuhrAthan": "12:30 PM",
    "dhuhrIqamah": "12:45 PM",
    "asrAthan": "3:15 PM",
    "asrIqamah": "3:30 PM",
    "maghribAthan": "Sunset",
    "maghribIqamah": "+10 mins",
    "ishaAthan": "7:45 PM",
    "ishaIqamah": "8:00 PM",
    "jummahAthan": "12:30 PM",
    "jummahIqamah": "1:00 PM",
    "jummahKhateeb": "",
    "jummah1Athan": "12:30 PM",
    "jummah1Iqamah": "1:00 PM",
    "jummah2Athan": "1:40 PM",
    "jummah2Iqamah": "2:05 PM",
    "createdAt": "2026-12-20T00:00:00.197Z",
    "updatedAt": "2026-12-20T00:00:00.197Z"
  }
]
```

`maghribAthan: "Sunset"` resolves to the calculated sunset/maghrib time;
`maghribIqamah: "+10 mins"` resolves to prayer time + 10 minutes.

## `GET https://abuhuraira.org/api/prayer-times-cached` — calculated times + Hijri

```json
{
  "timings": {
    "Fajr": "06:20", "Sunrise": "07:47", "Dhuhr": "12:15", "Asr": "14:26",
    "Sunset": "16:43", "Maghrib": "16:43", "Isha": "18:10",
    "Imsak": "06:10", "Midnight": "00:15", "Firstthird": "21:45", "Lastthird": "02:46"
  },
  "hijri": {
    "date": "11-07-1448", "format": "DD-MM-YYYY", "day": "11",
    "weekday": { "en": "Al Ahad", "ar": "الأحد" },
    "month": { "number": 7, "en": "Rajab", "ar": "رجب", "days": 30 },
    "year": "1448", "designation": { "abbreviated": "AH", "expanded": "Anno Hegirae" },
    "holidays": [], "adjustedHolidays": [], "method": "HJCoSA"
  }
}
```

## `GET https://abuhuraira.org/api/org-settings` — org metadata

Contains `display_name` ("Abu Huraira Center"), `timezone`
("America/Toronto") and theme/branding fields. The app uses the timezone as
the default when configured to `America/Toronto`; the field is informational.

## `GET https://abuhuraira.org/api/weather` — optional

`{"temperature":4.2,"apparentTemperature":0.6,"humidity":82,"windSpeed":11.1,"isDay":true,"weatherCode":3,"label":"Overcast","high":5.2,"low":-0.4,"location":"North York, ON"}`.
Not used in v1.
