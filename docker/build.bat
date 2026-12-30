@echo off

docker build --no-cache -f "%~dp0Dockerfile" -t power2all/torrust-actix:v4.3.0 -t power2all/torrust-actix:latest "%~dp0.." || exit /b 1
docker push power2all/torrust-actix:v4.3.0 || exit /b 1
docker push power2all/torrust-actix:latest || exit /b 1