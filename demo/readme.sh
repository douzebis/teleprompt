cd ~/incident
wc -l access.log
cut -d' ' -f1 access.log | sort | uniq -c | sort -rn
less access.log
