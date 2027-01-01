```sh
run weather
```

![The clock with the weather now and the next hours](../pictures/weather.png)

### The first time

Type the name of your town and choose it in the list. Flyback asks whether the app may use the network, and keeps your answer.

### Three pages

Left and right go from the clock with today's weather to the days to come, and to a large clock.

OK opens the settings: place, Celsius or Fahrenheit, 24 or 12 hours.

### Without a network

The last forecast stays, and says from when it is.

### Who hears of it

The data is from [Open-Meteo.com](https://open-meteo.com/). They get the place, rounded to about a kilometre, and your address in the internet, at most every 15 minutes.

### The clock is wrong

The time comes from your router. Flyback only has to know where you live:

```sh
zone cet            # Central Europe, summer time included
zone uk
zone +5:30
```
