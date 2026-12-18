#!/usr/bin/env perl
# A product keeps to its own tables through the storage its store lends it (sync-server.md §5.3). Reads every .rs file
# under the product source it is given, whole, and names, at its file and line, each thing that is the store's alone: a
# `sync.*` table in any case, an advisory lock, or a module in which sync_postgres keeps the engine's tables and claims,
# whether a path names it or a `use` does, across lines and nested braces, a glob included. Exits 1 when it names one,
# and 2, saying why, when the source is no directory, holds no .rs file, or a directory or a file cannot be read.
# packages/sync's check-dependencies.sh runs it over the library's product crates, a service's script over its own.
use strict;
use warnings;
use File::Find;

my %engine = map { $_ => 1 } qw(accounts claims erased_accounts meta replicas requests results revisions rows scopes);

my ($source) = @ARGV;
my $unchecked = "so its rules are unchecked";
if (!defined $source) {
    print STDERR "check-dependencies.sh: check-product-source.pl was given no product source to read, so no rule is checked\n";
    exit 2;
}
if (!-d $source) {
    print STDERR "check-dependencies.sh: $source is no directory, $unchecked\n";
    exit 2;
}

my @files;
my $unread = 0;
find(sub {
    if (-d $_ && !(-r $_ && -x $_)) { print STDERR "check-dependencies.sh: $File::Find::name cannot be read, $unchecked\n"; $unread = 1 }
    push @files, $File::Find::name if -f $_ && /\.rs\z/;
}, $source);
exit 2 if $unread;
if (!@files) { print STDERR "check-dependencies.sh: $source holds no .rs file, $unchecked\n"; exit 2 }

my %why = (
    table => "names %s, but a product's SQL names only its own tables",
    lock => "names %s, but a product's SQL takes no advisory lock",
    module => "names sync_postgres::%s, but a product reaches no engine module of sync_postgres",
);

my $broken = 0;
for my $file (sort @files) {
    open(my $in, "<", $file) or do { print STDERR "check-dependencies.sh: $file cannot be read: $!, $unchecked\n"; exit 2 };
    my $text = do { local $/; <$in> };
    my $line = sub { 1 + (substr($text, 0, $_[0]) =~ tr/\n//) };
    my $found = sub {
        my ($at, $kind, $what) = @_;
        printf STDERR "check-dependencies.sh: %s:%d $why{$kind}\n", $file, $line->($at), $what;
        $broken = 1;
    };

    while ($text =~ /\bsync\.[a-z_]+/gi) { $found->($-[0], "table", $&) }
    while ($text =~ /\bpg_advisory\w*/gi) { $found->($-[0], "lock", $&) }
    while ($text =~ /\bsync_postgres\s*::\s*(\w+|\*)/g) {
        $found->($-[1], "module", $1) if $engine{$1} || $1 eq "*";
    }
    while ($text =~ /\bsync_postgres\s*::\s*\{/g) {
        my ($at, $depth, $start) = (pos($text), 1, undef);
        while ($depth > 0 && $at < length $text) {
            my $c = substr($text, $at, 1);
            if ($depth == 1 && !defined $start && $c =~ /[\w*]/) { $start = $at }
            $depth++ if $c eq "{";
            $depth-- if $c eq "}";
            if ($depth == 0 || ($depth == 1 && $c eq ",")) {
                my ($name) = defined $start ? substr($text, $start) =~ /\A(\w+|\*)/ : ();
                $found->($start, "module", $name) if defined $name && ($engine{$name} || $name eq "*");
                $start = undef;
            }
            $at++;
        }
    }
}
exit $broken;
