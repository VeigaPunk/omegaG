# Portable nginx image for the omegaG site.
# docker build -t omegag-website -f website/Dockerfile website
# docker run --rm -p 8080:80 omegag-website
# Keep this list equal to website/stage.sh (checks.mjs compares them).

FROM nginx:1.27-alpine
COPY index.html mapping.html style.css main.js robots.txt sitemap.xml site.webmanifest /usr/share/nginx/html/
COPY assets/ /usr/share/nginx/html/assets/
# Two static pages (index.html, mapping.html); the default nginx config serves them.
EXPOSE 80
