# OMDb ratings

An MBL plugin (`metadata.ratings`) that fetches IMDb, Rotten Tomatoes (critics) and
Metacritic ratings for films and shows from [OMDb](https://www.omdbapi.com), by IMDb id.

1. Get a free API key at omdbapi.com/apikey.aspx (1,000 requests a day).
2. In MBL: **Administration → Plugins → Catalogue**, install **OMDb ratings**, approve it,
   and paste the key in its settings.

MBL asks for at most 100 titles per hourly run and asks again on its usual schedule (daily
for titles released in the last 60 days, monthly in the last year, otherwise every 90 days).
The ratings show on title pages with the other sources; pick which in **Server settings →
Ratings**. They are stored apart from MDBList's, so both can be on.

Build: `plugins/package.sh omdb-ratings`.
