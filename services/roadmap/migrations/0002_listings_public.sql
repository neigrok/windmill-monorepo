-- The gallery's count of public listings, read from this index alone.
create index listings_public on roadmap.listings (reach) where reach = 'public';
