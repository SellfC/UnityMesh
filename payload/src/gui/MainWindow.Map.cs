using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;
using System.Windows.Threading;
using Microsoft.Win32;

using WpfApplication = System.Windows.Application;
using WpfBrush = System.Windows.Media.Brush;
using WpfBrushes = System.Windows.Media.Brushes;
using WpfColor = System.Windows.Media.Color;
using WpfColors = System.Windows.Media.Colors;
using WpfCheckBox = System.Windows.Controls.CheckBox;
using WpfButton = System.Windows.Controls.Button;
using WpfPath = System.Windows.Shapes.Path;
using WpfOrientation = System.Windows.Controls.Orientation;
using WpfHorizontalAlignment = System.Windows.HorizontalAlignment;
using WpfTextBox = System.Windows.Controls.TextBox;
using WpfComboBox = System.Windows.Controls.ComboBox;
using WinForms = System.Windows.Forms;

namespace UnityMeshVPNApp
{
    public partial class MainWindow : Window
    {
        private static readonly double[][,] _coastLandRings = new double[][,]
        {
            // 1. Full Eurasia mainland (Western Europe, Scandinavia, Siberia, East Asia, Indochina, India, Arabia, Mediterranean)
            new double[,]
            {
                { 43.5, -5.0 }, { 45.5, -1.2 }, { 48.4, -4.5 }, { 50.0, 1.5 }, { 51.2, 3.0 }, { 53.2, 4.9 }, { 53.6, 8.6 },
                { 55.5, 8.1 }, { 57.1, 8.6 }, { 57.7, 10.6 }, { 56.1, 10.3 }, { 55.4, 9.7 }, { 54.4, 10.2 },
                { 54.0, 11.0 }, { 54.4, 13.7 }, { 53.9, 14.3 }, { 54.8, 18.4 }, { 54.4, 19.7 }, { 55.0, 20.5 }, { 55.7, 21.1 },
                { 57.6, 21.7 }, { 57.0, 24.1 }, { 57.9, 24.4 }, { 59.4, 24.7 }, { 59.4, 28.0 }, { 59.95, 30.2 },
                { 60.5, 28.0 }, { 60.2, 24.94 }, { 60.0, 22.8 }, { 60.5, 21.3 }, { 62.5, 21.2 }, { 63.8, 22.8 }, { 65.0, 25.4 },
                { 65.8, 24.2 }, { 65.6, 22.2 }, { 63.8, 20.3 }, { 62.4, 17.4 }, { 60.7, 17.2 }, { 59.3, 18.4 }, { 57.7, 16.7 },
                { 56.2, 15.6 }, { 55.4, 14.2 }, { 55.6, 12.9 }, { 56.1, 12.6 }, { 57.7, 11.8 }, { 59.1, 10.7 }, { 58.0, 7.5 },
                { 59.0, 5.6 }, { 60.4, 5.3 }, { 62.5, 6.2 }, { 64.0, 10.0 }, { 67.3, 14.4 }, { 69.6, 18.9 }, { 71.1, 25.8 },
                { 70.4, 31.1 }, { 69.1, 33.4 }, { 69.0, 36.5 }, { 67.2, 41.2 }, { 66.1, 38.0 }, { 66.7, 33.0 }, { 65.2, 34.7 },
                { 64.0, 38.0 }, { 64.7, 40.5 }, { 66.0, 39.8 }, { 67.9, 44.2 }, { 66.8, 44.5 }, { 67.6, 48.0 }, { 68.9, 53.0 },
                { 69.7, 60.5 }, { 72.8, 70.0 }, { 73.5, 85.0 }, { 77.5, 104.0 }, { 73.5, 125.0 }, { 71.0, 150.0 }, { 68.8, 172.0 },
                { 64.5, 172.0 }, { 60.0, 165.0 }, { 51.0, 156.7 }, { 61.5, 162.0 }, { 59.5, 143.0 }, { 54.0, 138.0 },
                { 43.0, 132.0 }, { 38.0, 128.5 }, { 35.1, 129.0 }, { 35.0, 126.5 }, { 39.5, 124.0 }, { 37.5, 122.0 },
                { 31.2, 121.9 }, { 23.0, 116.5 }, { 21.5, 108.5 }, { 16.0, 108.2 }, { 8.6, 105.0 }, { 13.5, 100.5 },
                { 1.3, 103.8 }, { 6.5, 100.0 }, { 16.5, 97.6 }, { 16.0, 94.3 }, { 22.3, 91.8 }, { 21.6, 89.0 },
                { 16.5, 82.2 }, { 13.0, 80.3 }, { 8.1, 77.5 }, { 15.4, 73.8 }, { 19.1, 72.8 }, { 21.5, 72.2 },
                { 20.7, 70.4 }, { 23.0, 68.9 }, { 24.8, 67.0 }, { 25.4, 57.5 }, { 27.1, 56.3 }, { 30.0, 48.5 },
                { 25.3, 51.5 }, { 25.2, 55.3 }, { 22.5, 59.8 }, { 17.0, 54.1 }, { 12.6, 43.5 }, { 21.5, 39.1 },
                { 29.5, 34.9 }, { 28.0, 33.7 }, { 31.2, 32.5 }, { 33.9, 35.5 }, { 36.8, 35.8 }, { 36.5, 34.0 },
                { 36.8, 27.3 }, { 40.1, 26.4 }, { 40.9, 25.0 }, { 37.9, 23.7 }, { 36.8, 22.5 }, { 39.6, 20.1 },
                { 43.5, 16.4 }, { 45.6, 13.8 }, { 41.1, 16.9 }, { 38.0, 15.6 }, { 41.9, 12.5 }, { 44.4, 8.9 },
                { 43.3, 5.4 }, { 41.4, 2.2 }, { 36.1, -5.3 }, { 38.7, -9.4 }
            },
            // 2. Africa mainland
            new double[,]
            {
                { 35.8, -5.8 }, { 36.8, 3.0 }, { 37.3, 9.8 }, { 33.9, 10.8 }, { 31.2, 20.0 }, { 31.2, 32.3 },
                { 27.5, 34.0 }, { 19.6, 37.2 }, { 15.6, 39.5 }, { 12.6, 43.3 }, { 11.8, 51.3 }, { 2.0, 45.3 },
                { -4.0, 39.7 }, { -11.0, 40.5 }, { -19.8, 35.0 }, { -26.0, 32.6 }, { -34.0, 25.6 }, { -34.8, 20.0 },
                { -33.9, 18.4 }, { -22.9, 14.5 }, { -12.5, 13.4 }, { -5.8, 12.2 }, { 4.0, 9.5 }, { 6.4, 3.4 },
                { 4.8, -7.5 }, { 8.5, -13.2 }, { 14.7, -17.4 }, { 21.0, -17.0 }, { 30.4, -9.6 }, { 34.0, -6.8 }
            },
            // 3. North & Central America mainland
            new double[,]
            {
                { 66.0, -168.0 }, { 71.3, -156.8 }, { 70.0, -130.0 }, { 68.5, -95.0 }, { 63.0, -90.0 }, { 52.0, -80.5 },
                { 62.5, -77.5 }, { 59.0, -64.0 }, { 52.0, -55.6 }, { 46.5, -60.5 }, { 44.6, -63.6 }, { 41.7, -70.0 },
                { 40.7, -74.0 }, { 35.2, -75.5 }, { 30.3, -81.4 }, { 25.2, -80.3 }, { 27.8, -82.8 }, { 30.0, -88.0 },
                { 29.0, -94.8 }, { 22.0, -97.7 }, { 19.2, -96.1 }, { 21.4, -87.0 }, { 16.0, -88.5 }, { 15.0, -83.2 },
                { 9.0, -79.5 }, { 7.5, -80.5 }, { 14.0, -91.5 }, { 16.8, -99.9 }, { 23.2, -106.4 }, { 31.5, -114.5 },
                { 23.0, -110.0 }, { 32.5, -117.1 }, { 37.8, -122.4 }, { 48.4, -124.7 }, { 55.0, -133.0 }, { 60.5, -149.5 },
                { 54.5, -163.0 }, { 60.0, -166.0 }
            },
            // 4. South America mainland
            new double[,]
            {
                { 11.0, -74.8 }, { 12.2, -71.5 }, { 10.5, -62.0 }, { 5.0, -52.5 }, { 0.5, -49.0 }, { -3.7, -38.5 },
                { -6.0, -35.0 }, { -13.0, -38.5 }, { -23.0, -43.2 }, { -33.7, -53.4 }, { -35.0, -57.0 }, { -42.5, -64.0 },
                { -52.0, -68.5 }, { -55.0, -67.0 }, { -52.5, -75.0 }, { -42.0, -74.0 }, { -33.0, -71.6 }, { -18.5, -70.4 },
                { -12.0, -77.1 }, { -4.5, -81.3 }, { -1.5, -80.8 }, { 5.0, -77.5 }, { 8.5, -77.3 }
            },
            // 5. Australia mainland
            new double[,]
            {
                { -12.4, 130.8 }, { -12.2, 136.8 }, { -17.0, 139.0 }, { -10.8, 142.5 }, { -19.3, 146.8 }, { -27.5, 153.5 },
                { -33.9, 151.3 }, { -37.5, 150.0 }, { -38.5, 144.8 }, { -35.0, 138.5 }, { -32.0, 133.0 }, { -33.9, 121.9 },
                { -34.4, 115.1 }, { -32.0, 115.8 }, { -22.0, 114.1 }, { -18.0, 122.2 }
            },
            // 6. Greenland
            new double[,]
            {
                { 60.0, -44.0 }, { 65.5, -37.5 }, { 72.0, -22.0 }, { 81.5, -18.0 }, { 82.8, -35.0 }, { 78.0, -68.0 },
                { 73.0, -56.0 }, { 64.2, -51.7 }
            },
            // 7. Great Britain
            new double[,]
            {
                { 50.1, -5.5 }, { 51.4, -3.2 }, { 52.8, -4.1 }, { 54.5, -3.5 }, { 56.0, -4.8 }, { 58.6, -3.1 },
                { 57.6, -1.8 }, { 56.0, -2.7 }, { 54.5, -0.8 }, { 52.7, 1.7 }, { 51.1, 1.4 }, { 50.6, -1.8 }
            },
            // 8. Ireland
            new double[,]
            {
                { 51.6, -9.5 }, { 53.2, -9.8 }, { 55.2, -7.4 }, { 54.6, -5.6 }, { 52.2, -6.4 }
            },
            // 9. Iceland
            new double[,]
            {
                { 63.4, -19.0 }, { 64.2, -22.5 }, { 66.2, -23.0 }, { 66.3, -15.0 }, { 64.5, -14.0 }
            },
            // 10. Japan (main islands chain)
            new double[,]
            {
                { 31.4, 130.5 }, { 33.8, 130.2 }, { 35.5, 135.5 }, { 38.5, 139.5 }, { 43.4, 141.3 }, { 45.4, 141.9 },
                { 43.2, 145.6 }, { 41.3, 141.4 }, { 38.3, 141.5 }, { 35.6, 140.8 }, { 34.4, 136.9 }, { 32.8, 132.8 }
            },
            // 11. Madagascar
            new double[,]
            {
                { -12.0, 49.3 }, { -15.5, 50.4 }, { -24.5, 47.2 }, { -25.5, 45.2 }, { -20.3, 44.3 }, { -15.7, 46.3 }
            },
            // 12. Sri Lanka
            new double[,]
            {
                { 9.7, 80.1 }, { 8.0, 81.6 }, { 6.0, 80.5 }, { 7.2, 79.8 }
            },
            // 13. Sumatra
            new double[,]
            {
                { 5.5, 95.3 }, { 3.5, 99.0 }, { -1.0, 104.2 }, { -5.9, 105.9 }, { -5.5, 104.5 }, { 1.5, 98.0 }
            },
            // 14. Java
            new double[,]
            {
                { -6.0, 105.9 }, { -6.9, 112.8 }, { -8.5, 114.4 }, { -8.2, 111.0 }, { -7.0, 106.5 }
            },
            // 15. Borneo
            new double[,]
            {
                { 6.9, 117.0 }, { 5.2, 119.0 }, { -3.5, 116.2 }, { -3.4, 111.0 }, { 1.5, 109.2 }, { 4.2, 113.8 }
            },
            // 16. Papua New Guinea
            new double[,]
            {
                { -1.5, 131.0 }, { -2.5, 141.0 }, { -6.5, 147.5 }, { -10.5, 150.5 }, { -8.5, 143.0 }, { -4.5, 135.5 }
            },
            // 17. New Zealand
            new double[,]
            {
                { -34.5, 172.7 }, { -37.7, 178.5 }, { -41.3, 175.2 }, { -46.5, 168.0 }, { -43.0, 170.5 }, { -38.5, 174.5 }
            },
            // 18. Taiwan & Philippines Luzon
            new double[,]
            {
                { 25.3, 121.6 }, { 22.0, 120.8 }, { 23.0, 120.1 }, { 24.8, 121.0 }
            },
            new double[,]
            {
                { 18.5, 121.2 }, { 14.0, 123.8 }, { 12.8, 123.5 }, { 14.6, 120.4 }, { 17.5, 120.4 }
            },
            // 19. Cuba
            new double[,]
            {
                { 21.8, -84.9 }, { 23.2, -81.0 }, { 20.2, -74.2 }, { 19.9, -77.5 }, { 21.5, -82.0 }
            },
            // 20. Zealand & Gotland (European islands)
            new double[,]
            {
                { 55.1, 11.4 }, { 56.0, 12.6 }, { 55.5, 12.4 }, { 55.0, 12.1 }
            },
            new double[,]
            {
                { 57.0, 18.2 }, { 57.9, 19.0 }, { 57.4, 18.8 }
            }
        };

        private static readonly double[][,] _seaCutoutRings = new double[][,]
        {
            // Black Sea + Sea of Azov (detailed Crimea, Azov, Taganrog Bay below Rostov-on-Don 47.22N, 39.71E)
            new double[,]
            {
                { 41.15, 29.05 }, { 42.1, 27.9 }, { 43.2, 27.95 }, { 44.2, 28.65 }, { 45.2, 29.7 },
                { 46.45, 30.75 }, { 46.6, 32.3 }, { 46.1, 33.4 }, { 45.4, 32.5 }, { 44.5, 33.5 },
                { 44.4, 34.15 }, { 45.0, 35.4 }, { 45.2, 36.45 }, { 45.42, 36.68 },
                { 45.7, 35.0 }, { 46.2, 35.1 }, { 46.75, 36.8 }, { 47.08, 37.55 }, { 47.18, 39.25 },
                { 46.9, 38.9 }, { 46.7, 38.25 }, { 45.9, 38.0 }, { 45.35, 37.05 },
                { 44.9, 37.3 }, { 44.65, 37.8 }, { 44.1, 39.05 }, { 43.58, 39.72 }, { 42.9, 41.0 },
                { 41.65, 41.63 }, { 41.02, 39.72 }, { 41.32, 36.33 }, { 42.02, 35.15 }, { 41.9, 33.9 }, { 41.2, 31.4 }
            },
            // Caspian Sea
            new double[,]
            {
                { 36.7, 53.0 }, { 37.5, 49.5 }, { 40.4, 50.0 }, { 44.0, 47.6 }, { 46.4, 48.2 }, { 47.0, 52.0 },
                { 44.8, 51.0 }, { 41.6, 52.6 }, { 39.0, 53.3 }
            },
            // Lake Ladoga
            new double[,]
            {
                { 60.0, 31.1 }, { 61.1, 30.0 }, { 61.7, 31.5 }, { 60.8, 32.8 }
            }
        };

        private static readonly Dictionary<string, string> _ruCityMap = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            { "Rostov-on-Don", "Ростов-на-Дону" },
            { "Rostov on Don", "Ростов-на-Дону" },
            { "Moscow", "Москва" },
            { "Saint Petersburg", "Санкт-Петербург" },
            { "St Petersburg", "Санкт-Петербург" },
            { "St. Petersburg", "Санкт-Петербург" },
            { "Krasnodar", "Краснодар" },
            { "Kazan", "Казань" },
            { "Novosibirsk", "Новосибирск" },
            { "Yekaterinburg", "Екатеринбург" },
            { "Ekaterinburg", "Екатеринбург" },
            { "Nizhny Novgorod", "Нижний Новгород" },
            { "Samara", "Самара" },
            { "Voronezh", "Воронеж" },
            { "Volgograd", "Волгоград" },
            { "Sochi", "Сочи" },
            { "Ufa", "Уфа" },
            { "Perm", "Пермь" },
            { "Chelyabinsk", "Челябинск" },
            { "Omsk", "Омск" },
            { "Krasnoyarsk", "Красноярск" },
            { "Kaliningrad", "Калининград" },
            { "Murmansk", "Мурманск" },
            { "Vladivostok", "Владивосток" },
            { "Saratov", "Саратов" },
            { "Tyumen", "Тюмень" },
            { "Tolyatti", "Тольятти" },
            { "Izhevsk", "Ижевск" },
            { "Barnaul", "Барнаул" },
            { "Ulyanovsk", "Ульяновск" },
            { "Irkutsk", "Иркутск" },
            { "Khabarovsk", "Хабаровск" },
            { "Yaroslavl", "Ярославль" },
            { "Makhachkala", "Махачкала" },
            { "Tomsk", "Томск" },
            { "Orenburg", "Оренбург" },
            { "Kemerovo", "Кемерово" },
            { "Novokuznetsk", "Новокузнецк" },
            { "Ryazan", "Рязань" },
            { "Astrakhan", "Астрахань" },
            { "Penza", "Пенза" },
            { "Lipetsk", "Липецк" },
            { "Tula", "Тула" },
            { "Kirov", "Киров" },
            { "Cheboksary", "Чебоксары" },
            { "Kursk", "Курск" },
            { "Stavropol", "Ставрополь" },
            { "Belgorod", "Белгород" },
            { "Taganrog", "Таганрог" },
            { "Shakhty", "Шахты" },
            { "Helsinki", "Хельсинки" },
            { "Stockholm", "Стокгольм" },
            { "Frankfurt", "Франкфурт" },
            { "Frankfurt am Main", "Франкфурт" },
            { "Amsterdam", "Амстердам" },
            { "Warsaw", "Варшава" },
            { "Berlin", "Берлин" },
            { "Minsk", "Минск" },
            { "Almaty", "Алматы" },
            { "Astana", "Астана" },
            { "Paris", "Париж" },
            { "London", "Лондон" },
            { "Vienna", "Вена" },
            { "Prague", "Прага" },
            { "Zurich", "Цюрих" },
            { "Tallinn", "Таллин" },
            { "Riga", "Рига" },
            { "Vilnius", "Вильнюс" },
            { "Istanbul", "Стамбул" },
            { "Singapore", "Сингапур" },
            { "Tokyo", "Токио" },
            { "New York", "Нью-Йорк" },
            { "Los Angeles", "Лос-Анджелес" },
            { "Milan", "Милан" },
            { "Madrid", "Мадрид" },
            { "Sofia", "София" },
            { "Bucharest", "Бухарест" },
            { "Oslo", "Осло" },
            { "Copenhagen", "Копенгаген" },
            { "Dublin", "Дублин" },
            { "Brussels", "Брюссель" },
            { "Lisbon", "Лиссабон" },
            { "Nuremberg", "Нюрнберг" },
            { "Falkenstein", "Фалькенштейн" },
            { "Munich", "Мюнхен" },
            { "Düsseldorf", "Дюссельдорф" },
            { "Dusseldorf", "Дюссельдорф" },
            { "Rotterdam", "Роттердам" },
            { "The Hague", "Гаага" },
            { "Malmö", "Мальмё" },
            { "Malmo", "Мальмё" },
            { "Gothenburg", "Гётеборг" },
            { "Espoo", "Эспоо" },
            { "Tampere", "Тампере" },
            { "Kista", "Стокгольм" },
            { "Solna", "Стокгольм" },
            { "Bromma", "Стокгольм" },
            { "Bangalore", "Бангалор" },
            { "Bengaluru", "Бангалор" },
            { "Mumbai", "Мумбаи" },
            { "Delhi", "Дели" },
            { "New Delhi", "Дели" },
            { "Chennai", "Ченнаи" },
            { "Hyderabad", "Хайдарабад" },
            { "Seoul", "Сеул" },
            { "Hong Kong", "Гонконг" },
            { "Bangkok", "Бангкок" },
            { "Dubai", "Дубай" },
            { "Sydney", "Сидней" },
            { "Toronto", "Торонто" },
            { "São Paulo", "Сан-Паулу" },
            { "Sao Paulo", "Сан-Паулу" },
            { "Kyiv", "Киев" },
            { "Kiev", "Киев" },
            { "Lagos", "Лагос" }
        };

        private static string CleanRussianCityName(string rawCity, string rawRegion)
        {
            string s = string.IsNullOrEmpty(rawCity) ? "" : rawCity.Trim();
            if (!string.IsNullOrEmpty(s))
            {
                s = s.Replace("\u00AB", "").Replace("\u00BB", "").Replace("\"", "").Replace("'", "").Trim();
                string[] prefixes = new string[]
                {
                    "муниципальное образование ",
                    "городской округ ",
                    "городское поселение ",
                    "сельское поселение ",
                    "рабочий посёлок ",
                    "посёлок городского типа ",
                    "город ",
                    "г. "
                };
                bool changed = true;
                while (changed && s.Length > 0)
                {
                    changed = false;
                    for (int i = 0; i < prefixes.Length; i++)
                    {
                        if (s.StartsWith(prefixes[i], StringComparison.OrdinalIgnoreCase))
                        {
                            s = s.Substring(prefixes[i].Length).Trim();
                            changed = true;
                            break;
                        }
                    }
                }
                string mapped;
                if (_ruCityMap.TryGetValue(s, out mapped))
                {
                    s = mapped;
                }
            }
            if (string.IsNullOrEmpty(s) && !string.IsNullOrEmpty(rawRegion))
            {
                s = rawRegion.Trim();
            }
            return s;
        }

        private static string FetchDirectJson(string url, int timeoutMs)
        {
            return FetchHttpJsonInternal(url, null, timeoutMs);
        }

        private static string FetchProxiedJson(string url, string proxyUrl, int timeoutMs)
        {
            return FetchHttpJsonInternal(url, proxyUrl, timeoutMs);
        }

        private static string FetchHttpJsonInternal(string url, string proxyUrl, int timeoutMs)
        {
            try
            {
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(url);
                req.Method = "GET";
                req.Proxy = string.IsNullOrEmpty(proxyUrl) ? null : new WebProxy(proxyUrl);
                req.Timeout = timeoutMs;
                req.ReadWriteTimeout = timeoutMs;
                req.KeepAlive = false;
                req.UserAgent = "UnityMeshVPN/3.8";
                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                using (StreamReader sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                {
                    return sr.ReadToEnd();
                }
            }
            catch (WebException wex)
            {
                try { if (wex.Response != null) wex.Response.Close(); } catch { }
                return "";
            }
            catch
            {
                return "";
            }
        }

        public static bool TryGuessCityFromLabel(string label, out string city, out double lat, out double lon)
        {
            city = "";
            lat = 0.0;
            lon = 0.0;
            if (string.IsNullOrWhiteSpace(label)) return false;
            string l = label.ToLowerInvariant();
            if (l.Contains("швец") || l.Contains("sweden") || l.Contains("stockholm") || l.Contains("стокгольм") || l.Contains("🇸🇪")) { city = "Стокгольм"; lat = 59.3293; lon = 18.0686; return true; }
            if (l.Contains("нидерланд") || l.Contains("голланд") || l.Contains("netherlands") || l.Contains("holland") || l.Contains("amsterdam") || l.Contains("амстердам") || l.Contains("🇳🇱")) { city = "Амстердам"; lat = 52.3676; lon = 4.9041; return true; }
            if (l.Contains("герман") || l.Contains("germany") || l.Contains("frankfurt") || l.Contains("франкфурт") || l.Contains("berlin") || l.Contains("берлин") || l.Contains("munich") || l.Contains("мюнхен") || l.Contains("nuremberg") || l.Contains("🇩🇪")) { city = "Франкфурт"; lat = 50.1109; lon = 8.6821; return true; }
            if (l.Contains("финлянд") || l.Contains("finland") || l.Contains("helsinki") || l.Contains("хельсинки") || l.Contains("🇫🇮")) { city = "Хельсинки"; lat = 60.1699; lon = 24.9384; return true; }
            if (l.Contains("польш") || l.Contains("poland") || l.Contains("warsaw") || l.Contains("варшава") || l.Contains("🇵🇱")) { city = "Варшава"; lat = 52.2297; lon = 21.0122; return true; }
            if (l.Contains("франц") || l.Contains("france") || l.Contains("paris") || l.Contains("париж") || l.Contains("🇫🇷")) { city = "Париж"; lat = 48.8566; lon = 2.3522; return true; }
            if (l.Contains("великобрит") || l.Contains("англ") || l.Contains("britain") || l.Contains("london") || l.Contains("лондон") || l.Contains("🇬🇧")) { city = "Лондон"; lat = 51.5072; lon = -0.1276; return true; }
            if (l.Contains("сша") || l.Contains("америк") || l.Contains("usa") || l.Contains("united states") || l.Contains("new york") || l.Contains("нью-йорк") || l.Contains("🇺🇸")) { city = "Нью-Йорк"; lat = 40.7128; lon = -74.0060; return true; }
            if (l.Contains("турц") || l.Contains("turkey") || l.Contains("istanbul") || l.Contains("стамбул") || l.Contains("🇹🇷")) { city = "Стамбул"; lat = 41.0082; lon = 28.9784; return true; }
            if (l.Contains("япон") || l.Contains("japan") || l.Contains("tokyo") || l.Contains("токио") || l.Contains("🇯🇵")) { city = "Токио"; lat = 35.6762; lon = 139.6503; return true; }
            if (l.Contains("сингапур") || l.Contains("singapore") || l.Contains("🇸🇬")) { city = "Сингапур"; lat = 1.3521; lon = 103.8198; return true; }
            if (l.Contains("швейцар") || l.Contains("switzerland") || l.Contains("zurich") || l.Contains("цюрих") || l.Contains("🇨🇭")) { city = "Цюрих"; lat = 47.3769; lon = 8.5417; return true; }
            if (l.Contains("эстон") || l.Contains("estonia") || l.Contains("tallinn") || l.Contains("таллин") || l.Contains("🇪🇪")) { city = "Таллин"; lat = 59.4370; lon = 24.7536; return true; }
            if (l.Contains("латв") || l.Contains("latvia") || l.Contains("riga") || l.Contains("рига") || l.Contains("🇱🇻")) { city = "Рига"; lat = 56.9496; lon = 24.1052; return true; }
            if (l.Contains("литв") || l.Contains("lithuania") || l.Contains("vilnius") || l.Contains("вильнюс") || l.Contains("🇱🇹")) { city = "Вильнюс"; lat = 54.6872; lon = 25.2797; return true; }
            if (l.Contains("чех") || l.Contains("czech") || l.Contains("prague") || l.Contains("прага") || l.Contains("🇨🇿")) { city = "Прага"; lat = 50.0755; lon = 14.4378; return true; }
            if (l.Contains("австр") || l.Contains("austria") || l.Contains("vienna") || l.Contains("вена") || l.Contains("🇦🇹")) { city = "Вена"; lat = 48.2082; lon = 16.3738; return true; }
            if (l.Contains("итал") || l.Contains("italy") || l.Contains("milan") || l.Contains("милан") || l.Contains("🇮🇹")) { city = "Милан"; lat = 45.4642; lon = 9.1900; return true; }
            if (l.Contains("испан") || l.Contains("spain") || l.Contains("madrid") || l.Contains("мадрид") || l.Contains("🇪🇸")) { city = "Мадрид"; lat = 40.4168; lon = -3.7038; return true; }
            if (l.Contains("казах") || l.Contains("kazakhstan") || l.Contains("almaty") || l.Contains("алматы") || l.Contains("🇰🇿")) { city = "Алматы"; lat = 43.2220; lon = 76.8512; return true; }
            if (l.Contains("норвег") || l.Contains("norway") || l.Contains("oslo") || l.Contains("осло") || l.Contains("🇳🇴")) { city = "Осло"; lat = 59.9139; lon = 10.7522; return true; }
            if (l.Contains("дани") || l.Contains("denmark") || l.Contains("copenhagen") || l.Contains("копенгаген") || l.Contains("🇩🇰")) { city = "Копенгаген"; lat = 55.6761; lon = 12.5683; return true; }
            if (l.Contains("ирланд") || l.Contains("ireland") || l.Contains("dublin") || l.Contains("дублин") || l.Contains("🇮🇪")) { city = "Дублин"; lat = 53.3498; lon = -6.2603; return true; }
            if (l.Contains("инди") || l.Contains("india") || l.Contains("bangalore") || l.Contains("bengaluru") || l.Contains("бангалор") || l.Contains("mumbai") || l.Contains("мумбаи") || l.Contains("🇮🇳")) { city = "Бангалор"; lat = 12.9716; lon = 77.5946; return true; }
            if (l.Contains("нигер") || l.Contains("nigeria") || l.Contains("lagos") || l.Contains("лагос") || l.Contains("🇳🇬")) { city = "Лагос"; lat = 6.5244; lon = 3.3792; return true; }
            if (l.Contains("украин") || l.Contains("ukraine") || l.Contains("kyiv") || l.Contains("kiev") || l.Contains("киев") || l.Contains("🇺🇦")) { city = "Киев"; lat = 50.4501; lon = 30.5234; return true; }
            if (l.Contains("оаэ") || l.Contains("эмират") || l.Contains("dubai") || l.Contains("дубай") || l.Contains("uae") || l.Contains("🇦🇪")) { city = "Дубай"; lat = 25.2048; lon = 55.2708; return true; }
            if (l.Contains("коре") || l.Contains("korea") || l.Contains("seoul") || l.Contains("сеул") || l.Contains("🇰🇷")) { city = "Сеул"; lat = 37.5665; lon = 126.9780; return true; }
            if (l.Contains("гонконг") || l.Contains("hong kong") || l.Contains("🇭🇰")) { city = "Гонконг"; lat = 22.3193; lon = 114.1694; return true; }
            if (l.Contains("австрал") || l.Contains("australia") || l.Contains("sydney") || l.Contains("сидней") || l.Contains("🇦🇺")) { city = "Сидней"; lat = -33.8688; lon = 151.2093; return true; }
            if (l.Contains("канад") || l.Contains("canada") || l.Contains("toronto") || l.Contains("торонто") || l.Contains("🇨🇦")) { city = "Торонто"; lat = 43.6532; lon = -79.3832; return true; }
            return false;
        }

        private static bool TryParseGeoResponseJson(string raw, out string outIp, out string outCity, out double outLat, out double outLon, bool allowRegionFallback)
        {
            outIp = "";
            outCity = "";
            outLat = 0.0;
            outLon = 0.0;
            if (string.IsNullOrEmpty(raw)) return false;
            try
            {
                JavaScriptSerializer ser = new JavaScriptSerializer();
                Dictionary<string, object> d = ser.Deserialize<Dictionary<string, object>>(raw);
                if (d == null) return false;
                if (d.ContainsKey("success") && !Convert.ToBoolean(d["success"])) return false;
                if (d.ContainsKey("status") && !string.Equals(GetStr(d, "status"), "success", StringComparison.OrdinalIgnoreCase)) return false;

                double lat = 0.0, lon = 0.0;
                bool hasCoords = (TryParseGeoDouble(d, "latitude", out lat) && TryParseGeoDouble(d, "longitude", out lon)) ||
                                 (TryParseGeoDouble(d, "lat", out lat) && TryParseGeoDouble(d, "lon", out lon));
                if (!hasCoords) return false;

                string fallback = allowRegionFallback ? GetStr(d, "region") : "";
                if (string.IsNullOrEmpty(fallback)) fallback = GetStr(d, "country");
                string city = CleanRussianCityName(GetStr(d, "city"), fallback);
                if (string.IsNullOrEmpty(city)) return false;

                outIp = GetStr(d, "ip");
                if (string.IsNullOrEmpty(outIp)) outIp = GetStr(d, "query");
                outCity = city;
                outLat = lat;
                outLon = lon;
                return true;
            }
            catch
            {
                return false;
            }
        }

        private static bool TryParseGeoDouble(Dictionary<string, object> d, string key, out double val)
        {
            val = 0.0;
            object obj;
            if (d == null || !d.TryGetValue(key, out obj) || obj == null) return false;
            return double.TryParse(Convert.ToString(obj, CultureInfo.InvariantCulture), NumberStyles.Float, CultureInfo.InvariantCulture, out val);
        }

        private void ApplyResolvedDestGeo(string city, double lat, double lon, string destKey, bool isFallback)
        {
            _resolvedDestKey = destKey ?? "";
            _destGeoCache[_resolvedDestKey] = new DestGeoEntry
            {
                City = city,
                Lat = lat,
                Lon = lon,
                SavedTicks = DateTime.UtcNow.Ticks,
                IsFallback = isFallback
            };

            _switchRequestedByAction = false;
            double distDeg = Math.Abs(lat - _dispDestLat) + Math.Abs(lon - _dispDestLon);
            bool cityChanged = !string.Equals(city, _dispDestCity, StringComparison.Ordinal);

            if (_modalDialogOpen)
            {
                _destCity = city;
                _destLat = lat;
                _destLon = lon;
                if (distDeg > 0.35 || cityChanged)
                {
                    _queuedDestCity = city;
                    _queuedDestLat = lat;
                    _queuedDestLon = lon;
                    _queuedSwitchPending = true;
                }
            }
            else if (_mapRetractHoldAtOrigin && _mapInitialSynced && IsWindowActivelyShown())
            {
                StartLaunchFromOriginToDest(lat, lon, city);
            }
            else
            {
                bool canAnimateSwitch = _mapInitialSynced && IsWindowActivelyShown() &&
                                        (_mapVisualMode == "on" || _mapTargetShowRoute) &&
                                        (_mapArcProgress > 0.15 || _mapSwitchActive) &&
                                        (distDeg > 0.35 || cityChanged);

                if (canAnimateSwitch)
                {
                    StartDestSwitchTransition(lat, lon, city);
                }
                else
                {
                    _destCity = city;
                    _destLat = lat;
                    _destLon = lon;
                    _dispDestCity = city;
                    _dispDestLat = lat;
                    _dispDestLon = lon;
                    double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                    double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                    if (!_mapAnimActive && !_mapSwitchActive)
                    {
                        ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                        _camInitialized = true;
                    }
                    RenderRouteMap();
                }
            }

            if (_lastStatus != null && _lastStatus.VpnEnabled && _statusSub != null)
            {
                string profLabel = !string.IsNullOrEmpty(_lastStatus.ActiveProfileLabel) ? _lastStatus.ActiveProfileLabel : "VPN-сервер";
                string pinTag = "";
                if (!string.IsNullOrEmpty(_lastStatus.PreferredProfile) && _lastStatus.PreferredProfile != "auto")
                {
                    if (_lastStatus.PreferredProfile.StartsWith("sub_auto_"))
                    {
                        pinTag = " \u2022 автоподбор";
                    }
                    else
                    {
                        pinTag = (_lastStatus.PreferredProfile == _lastStatus.ActiveProfile)
                            ? " \u2022 закреплён"
                            : " \u2022 резерв (аварийно)";
                    }
                }
                string heroSub = city + " \u2022 " + profLabel + pinTag;
                _lastHeroSub = heroSub;
                _statusSub.Text = heroSub;
                _statusSub.ToolTip = heroSub;
            }
        }

        private void RefreshOriginGeoAsync(bool force)
        {
            if (_geoInFlight || _allowClose) return;
            if (_lastStatus != null && _lastStatus.VpnEnabled && _lastStatus.FullVpn)
            {
                if (!_hasOriginGeo)
                {
                    _originCity = "Москва";
                    _originLat = 55.7558;
                    _originLon = 37.6173;
                    if (!_mapAnimActive && !_mapSwitchActive)
                    {
                        double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                        double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                        ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                        _camInitialized = true;
                    }
                    RenderRouteMap();
                }
                return;
            }
            if (!force && _hasOriginGeo)
            {
                long elapsed = DateTime.UtcNow.Ticks - _lastGeoSuccessTicks;
                if (elapsed < TimeSpan.FromSeconds(120).Ticks) return;
            }
            _geoInFlight = true;

            Task.Factory.StartNew(delegate()
            {
                string foundIp = "";
                string foundCity = "";
                double foundLat = 0.0;
                double foundLon = 0.0;
                bool ok = TryParseGeoResponseJson(FetchDirectJson("https://ipwho.is/?lang=ru", 4500), out foundIp, out foundCity, out foundLat, out foundLon, true);
                if (!ok)
                {
                    ok = TryParseGeoResponseJson(FetchDirectJson("https://get.geojs.io/v1/ip/geo.json", 4500), out foundIp, out foundCity, out foundLat, out foundLon, true);
                }

                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _geoInFlight = false;
                    if (_allowClose) return;
                    bool fullVpnNow = (_lastStatus != null && _lastStatus.VpnEnabled && _lastStatus.FullVpn);
                    if (ok && !fullVpnNow)
                    {
                        _originIp = foundIp;
                        _originCity = foundCity;
                        _originLat = foundLat;
                        _originLon = foundLon;
                        _hasOriginGeo = true;
                        _lastGeoSuccessTicks = DateTime.UtcNow.Ticks;
                    }
                    else if (!_hasOriginGeo)
                    {
                        _originCity = "Москва";
                        _originLat = 55.7558;
                        _originLon = 37.6173;
                    }
                    if (!_mapAnimActive && !_mapSwitchActive)
                    {
                        double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                        double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                        ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                        _camInitialized = true;
                    }
                    RenderRouteMap();
                }));
            });
        }

        private void RefreshDestGeoAsync(bool force, string activeProfileId, string activeProfileLabel, string serverHost, bool vpnEnabled)
        {
            if (_allowClose) return;
            string destKey = (vpnEnabled ? "on|" : "off|") + (activeProfileId ?? "") + "|" + (serverHost ?? "");
            if (!force && destKey == _resolvedDestKey)
            {
                DestGeoEntry curCached;
                if (!_destGeoCache.TryGetValue(destKey, out curCached) || !curCached.IsFallback ||
                    (DateTime.UtcNow.Ticks - curCached.SavedTicks) < TimeSpan.FromSeconds(30).Ticks)
                {
                    return;
                }
            }

            DestGeoEntry cached;
            if (!force && _destGeoCache.TryGetValue(destKey, out cached))
            {
                long ttlTicks = cached.IsFallback ? TimeSpan.FromSeconds(30).Ticks : TimeSpan.FromMinutes(10).Ticks;
                if ((DateTime.UtcNow.Ticks - cached.SavedTicks) < ttlTicks)
                {
                    ApplyResolvedDestGeo(cached.City, cached.Lat, cached.Lon, destKey, cached.IsFallback);
                    return;
                }
            }

            if (_destGeoInFlight)
            {
                _pendingDestKey = destKey;
                return;
            }
            _destGeoInFlight = true;
            _pendingDestKey = destKey;

            Task.Factory.StartNew(delegate()
            {
                string outDestCity = "";
                double outDestLat = 0.0;
                double outDestLon = 0.0;
                bool hasDest = false;
                bool isFallback = false;

                if (vpnEnabled)
                {
                    string dummyIp;
                    string proxyUrl = "http://127.0.0.1:10813";
                    hasDest = TryParseGeoResponseJson(FetchProxiedJson("https://ipwho.is/?lang=ru", proxyUrl, 4500), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                    if (!hasDest)
                    {
                        hasDest = TryParseGeoResponseJson(FetchProxiedJson("https://get.geojs.io/v1/ip/geo.json", proxyUrl, 4500), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                    }
                    if (!hasDest)
                    {
                        hasDest = TryParseGeoResponseJson(FetchProxiedJson("http://ip-api.com/json/?lang=ru&fields=status,city,country,lat,lon,query", proxyUrl, 4500), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                    }
                }

                if (!hasDest)
                {
                    if (!string.IsNullOrEmpty(serverHost))
                    {
                        try
                        {
                            string queryHost = serverHost;
                            System.Net.IPAddress parsedIp;
                            if (!System.Net.IPAddress.TryParse(serverHost, out parsedIp))
                            {
                                System.Net.IPAddress[] addrs = Dns.GetHostAddresses(serverHost);
                                foreach (System.Net.IPAddress ipAddr in addrs)
                                {
                                    if (ipAddr.AddressFamily == AddressFamily.InterNetwork)
                                    {
                                        queryHost = ipAddr.ToString();
                                        break;
                                    }
                                }
                            }
                            string dummyIp;
                            hasDest = TryParseGeoResponseJson(FetchDirectJson("https://ipwho.is/" + Uri.EscapeDataString(queryHost) + "?lang=ru", 4000), out dummyIp, out outDestCity, out outDestLat, out outDestLon, false);
                        }
                        catch { }
                    }

                    if (!hasDest)
                    {
                        string gCity;
                        double gLat, gLon;
                        if (TryGuessCityFromLabel(activeProfileLabel, out gCity, out gLat, out gLon))
                        {
                            outDestCity = gCity;
                            outDestLat = gLat;
                            outDestLon = gLon;
                            hasDest = true;
                            isFallback = true;
                        }
                    }

                    if (!hasDest)
                    {
                        outDestCity = "Европа";
                        outDestLat = 50.1109;
                        outDestLon = 8.6821;
                        hasDest = true;
                        if (vpnEnabled) isFallback = true;
                    }
                }

                this.Dispatcher.BeginInvoke(new Action(delegate()
                {
                    _destGeoInFlight = false;
                    if (_allowClose) return;
                    if (hasDest)
                    {
                        ApplyResolvedDestGeo(outDestCity, outDestLat, outDestLon, destKey, isFallback);
                    }
                    if (!string.IsNullOrEmpty(_pendingDestKey) && _pendingDestKey != destKey && _lastStatus != null)
                    {
                        RefreshDestGeoAsync(false, _lastStatus.ActiveProfile, _lastStatus.ActiveProfileLabel, _lastStatus.ServerHost, _lastStatus.VpnEnabled);
                    }
                }));
            });
        }

        private static double MercatorY(double latDeg)
        {
            double clamped = Math.Max(-80.0, Math.Min(80.0, latDeg));
            double rad = clamped * Math.PI / 180.0;
            return Math.Log(Math.Tan(Math.PI / 4.0 + rad / 2.0));
        }

        private static System.Windows.Point ProjectGeoPoint(double lat, double lon, double minLon, double maxLon, double minMercY, double maxMercY, double w, double h)
        {
            double x = ((lon - minLon) / Math.Max(0.001, maxLon - minLon)) * w;
            double my = MercatorY(lat);
            double y = (1.0 - ((my - minMercY) / Math.Max(0.001, maxMercY - minMercY))) * h;
            return new System.Windows.Point(x, y);
        }

        private static double Clamp01(double v)
        {
            return (v < 0.0) ? 0.0 : ((v > 1.0) ? 1.0 : v);
        }

        private static double Lerp(double a, double b, double t)
        {
            return a + (b - a) * t;
        }

        private static double EaseOutCubic(double t)
        {
            double u = 1.0 - Clamp01(t);
            return 1.0 - u * u * u;
        }

        private static double EaseInOutCubic(double t)
        {
            t = Clamp01(t);
            return (t < 0.5) ? (4.0 * t * t * t) : (1.0 - Math.Pow(-2.0 * t + 2.0, 3.0) / 2.0);
        }

        private static double EaseInOutQuart(double t)
        {
            t = Clamp01(t);
            return (t < 0.5) ? (8.0 * t * t * t * t) : (1.0 - Math.Pow(-2.0 * t + 2.0, 4.0) / 2.0);
        }

        private static double EaseOutQuint(double t)
        {
            double u = 1.0 - Clamp01(t);
            return 1.0 - u * u * u * u * u;
        }

        private static double EaseInOutQuint(double t)
        {
            t = Clamp01(t);
            if (t < 0.5) return 16.0 * t * t * t * t * t;
            double u = -2.0 * t + 2.0;
            return 1.0 - (u * u * u * u * u) * 0.5;
        }

        private static WpfColor LerpColor(WpfColor a, WpfColor b, double t)
        {
            double u = Clamp01(t);
            return WpfColor.FromArgb(
                (byte)Math.Round(a.A + (b.A - a.A) * u),
                (byte)Math.Round(a.R + (b.R - a.R) * u),
                (byte)Math.Round(a.G + (b.G - a.G) * u),
                (byte)Math.Round(a.B + (b.B - a.B) * u));
        }

        private static System.Windows.Point EvalQuadBezier(System.Windows.Point p0, System.Windows.Point ctrl, System.Windows.Point p1, double u)
        {
            double inv = 1.0 - u;
            return new System.Windows.Point(
                inv * inv * p0.X + 2.0 * inv * u * ctrl.X + u * u * p1.X,
                inv * inv * p0.Y + 2.0 * inv * u * ctrl.Y + u * u * p1.Y);
        }

        private static Geometry BuildQuadSubArcGeometry(System.Windows.Point p0, System.Windows.Point ctrl, System.Windows.Point p1,
            double u0, double u1, out System.Windows.Point endPt)
        {
            double a0x = p0.X + (ctrl.X - p0.X) * u1;
            double a0y = p0.Y + (ctrl.Y - p0.Y) * u1;
            double a1x = ctrl.X + (p1.X - ctrl.X) * u1;
            double a1y = ctrl.Y + (p1.Y - ctrl.Y) * u1;
            endPt = new System.Windows.Point(a0x + (a1x - a0x) * u1, a0y + (a1y - a0y) * u1);

            System.Windows.Point segStart = p0;
            System.Windows.Point segCtrl = new System.Windows.Point(a0x, a0y);
            if (u0 > 0.001 && u1 > u0)
            {
                double v = u0 / u1;
                double q0x = p0.X + (a0x - p0.X) * v;
                double q0y = p0.Y + (a0y - p0.Y) * v;
                double q1x = a0x + (endPt.X - a0x) * v;
                double q1y = a0y + (endPt.Y - a0y) * v;
                segStart = new System.Windows.Point(q0x + (q1x - q0x) * v, q0y + (q1y - q0y) * v);
                segCtrl = new System.Windows.Point(q1x, q1y);
            }

            PathGeometry g = new PathGeometry();
            PathFigure f = new PathFigure();
            f.StartPoint = segStart;
            f.IsClosed = false;
            f.Segments.Add(new QuadraticBezierSegment(segCtrl, endPt, true));
            g.Figures.Add(f);
            g.Freeze();
            return g;
        }

        private bool AnyVisualAnimRunning()
        {
            return _mapAnimActive || _mapSwitchActive || _mapRetractHoldAtOrigin || _mapRippleActive || _mapColorBlendActive ||
                   _mapConnectingPulseActive || _powerOrbitActive || (_powerOrbitOpacity > 0.005) ||
                   _powerPulseActive || _powerDetentActive ||
                   _tabSlideActive || _tabPillSpringActive || _tabTextBlendActive ||
                   _popoverAnimActive ||
                   (_popoverVisible && (_popoverHoverPillSpringActive ||
                    (_popoverHoverPillVisible && _popoverPillOpacity < 0.99) ||
                    (!_popoverHoverPillVisible && _popoverPillOpacity > 0.01))) ||
                   _updateProgAnimActive;
        }

        private void HookMapRendering(bool enable)
        {
            if (enable && !_mapRenderingHooked)
            {
                CompositionTarget.Rendering += OnMapRenderFrame;
                _mapRenderingHooked = true;
            }
            else if (!enable && _mapRenderingHooked)
            {
                CompositionTarget.Rendering -= OnMapRenderFrame;
                _mapRenderingHooked = false;
            }
        }

        private static void ClearPanelGpuCache(UIElement el)
        {
            if (el != null && el.CacheMode != null)
            {
                el.CacheMode = null;
            }
        }

        private static void EnsurePanelGpuCache(UIElement el)
        {
            if (el != null && el.CacheMode == null)
            {
                BitmapCache bc = new BitmapCache();
                bc.RenderAtScale = 1.5;
                bc.SnapsToDevicePixels = false;
                el.CacheMode = bc;
            }
        }

        private void StopMapAnimTimer(bool snapToTarget)
        {
            _mapAnimActive = false;
            _mapSwitchActive = false;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = false;
            _mapSwitchSwapped = false;
            _switchRequestedByAction = false;
            _mapRippleActive = false;
            _mapColorBlendActive = false;
            _mapConnectingPulseActive = false;
            _mapPulseHeadU = -1.0;
            _powerOrbitActive = false;
            _powerOrbitOpacity = 0.0;
            _powerPulseActive = false;
            _powerDetentActive = false;
            _tabSlideActive = false;
            _tabPillSpringActive = false;
            _tabTextBlendActive = false;
            _popoverAnimActive = false;
            _popoverHoverPillSpringActive = false;
            _updateProgAnimActive = false;
            HookMapRendering(false);
            if (_powerOrbitCanvas != null) _powerOrbitCanvas.Opacity = 0.0;
            if (_powerPulseRing != null) _powerPulseRing.Opacity = 0.0;
            if (_powerBtnScale != null) { _powerBtnScale.ScaleX = 1.0; _powerBtnScale.ScaleY = 1.0; }
            if (snapToTarget)
            {
                _dispDestLat = _destLat;
                _dispDestLon = _destLon;
                _dispDestCity = _destCity;
                double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
                double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
                _mapCameraZoom = _mapTargetShowRoute ? 1.0 : 0.0;
                _mapArcProgress = _mapTargetShowRoute ? 1.0 : 0.0;
                _mapRippleProgress = 1.0;
                _mapColorCurrent = _mapColorTo;
                RenderRouteMap();

                UIElement[] panels = new UIElement[] { _tabHomePanel, _tabAppsPanel, _tabSettingsPanel };
                TranslateTransform[] txList = new TranslateTransform[] { _tabHomeTranslate, _tabAppsTranslate, _tabSettingsTranslate };
                ScaleTransform[] scList = new ScaleTransform[] { _tabHomeScale, _tabAppsScale, _tabSettingsScale };
                for (int k = 0; k < 3; k++)
                {
                    ClearPanelGpuCache(panels[k]);
                    ResetTabPanelTransform(panels[k], txList[k], scList[k]);
                    if (panels[k] != null)
                    {
                        panels[k].Visibility = (k == _activeTabIndex) ? Visibility.Visible : Visibility.Collapsed;
                    }
                }
                _tabPillX = _tabPillTargetX;
                _tabPillVel = 0.0;
                if (_tabIndicatorTranslate != null) _tabIndicatorTranslate.X = _tabPillX;
                if (_tabIndicatorScale != null) _tabIndicatorScale.ScaleX = 1.0;
                if (_tabHomeTextBrush != null) _tabHomeTextBrush.Color = ColorFromHex((_activeTabIndex == 0) ? "#DEDAD2" : "#6E7278");
                if (_tabAppsTextBrush != null) _tabAppsTextBrush.Color = ColorFromHex((_activeTabIndex == 1) ? "#DEDAD2" : "#6E7278");
                if (_tabSettingsTextBrush != null) _tabSettingsTextBrush.Color = ColorFromHex((_activeTabIndex == 2) ? "#DEDAD2" : "#6E7278");

                if (_popoverVisible && _popoverLayer != null)
                {
                    ClosePopover(false);
                }
            }
        }

        private void StartArcColorTransition(string targetHex, bool animate)
        {
            WpfColor target = ColorFromHex(targetHex);
            if (!animate || !IsWindowActivelyShown())
            {
                _mapColorFrom = target;
                _mapColorTo = target;
                _mapColorCurrent = target;
                _mapColorBlendActive = false;
                return;
            }
            if (_mapColorTo == target && !_mapColorBlendActive) return;
            _mapColorFrom = _mapColorCurrent;
            _mapColorTo = target;
            _mapColorBlendStartStamp = Stopwatch.GetTimestamp();
            _mapColorBlendActive = true;
            HookMapRendering(true);
        }

        private void TriggerPowerPulse(string hex, bool withDetent)
        {
            if (_allowClose || !IsWindowActivelyShown()) return;
            if (_powerPulseBrush != null) _powerPulseBrush.Color = ColorFromHex(hex);
            _powerPulseActive = true;
            _powerPulseStartStamp = Stopwatch.GetTimestamp();
            if (withDetent)
            {
                _powerDetentActive = true;
                _powerDetentStartStamp = _powerPulseStartStamp;
            }
            HookMapRendering(true);
        }

        private void SetPowerOrbitActive(bool active, string hex, bool animate)
        {
            if (!string.IsNullOrEmpty(hex) && _powerOrbitBrush != null)
            {
                _powerOrbitBrush.Color = ColorFromHex(hex);
            }
            _powerOrbitActive = active && animate && IsWindowActivelyShown();
            if (_powerOrbitActive)
            {
                _powerOrbitLastStamp = Stopwatch.GetTimestamp();
                HookMapRendering(true);
            }
            else if (!animate)
            {
                _powerOrbitOpacity = 0.0;
                if (_powerOrbitCanvas != null) _powerOrbitCanvas.Opacity = 0.0;
            }
            else if (_powerOrbitOpacity > 0.005)
            {
                _powerOrbitLastStamp = Stopwatch.GetTimestamp();
                HookMapRendering(true);
            }
        }

        private void TriggerMapRipple(bool onDest)
        {
            if (_allowClose || !IsWindowActivelyShown()) return;
            _mapRippleActive = true;
            _mapRippleOnDest = onDest;
            _mapRippleProgress = 0.0;
            _mapRippleStartStamp = Stopwatch.GetTimestamp();
            HookMapRendering(true);
        }

        private void StartRetractToOriginForSwitch()
        {
            if (!_mapInitialSynced || !IsWindowActivelyShown()) return;
            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }
            _mapAnimActive = false;
            _mapTargetShowRoute = true;
            _swFromCx = _camCx;
            _swFromCy = _camCy;
            _swFromLogScale = _camLogScale;
            ComputeMidOriginCameraTarget(_originLat, _originLon, _swFromLogScale, _swFromLogScale, w, h, out _swMidCx, out _swMidCy, out _swMidLogScale);

            _mapSwitchFromArc = Math.Max(0.20, _mapArcProgress);
            _mapRetractHoldAtOrigin = true;
            _mapSwitchLaunchOnly = false;
            _mapSwitchSwapped = false;
            _mapSwitchLockRippleFired = false;
            _mapSwitchDurationMs = 560.0;
            _mapSwitchStartStamp = Stopwatch.GetTimestamp();
            _mapSwitchActive = true;
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void StartLaunchFromOriginToDest(double newLat, double newLon, string newCity)
        {
            _destLat = newLat;
            _destLon = newLon;
            _destCity = newCity;
            _dispDestLat = newLat;
            _dispDestLon = newLon;
            _dispDestCity = newCity;

            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, newLat, newLon, w, h, true, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }
            _swMidCx = _camCx;
            _swMidCy = _camCy;
            _swMidLogScale = _camLogScale;
            ComputeRouteCameraTarget(_originLat, _originLon, newLat, newLon, w, h, false, out _swToCx, out _swToCy, out _swToLogScale);

            _mapAnimActive = false;
            _mapTargetShowRoute = true;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = true;
            _mapSwitchSwapped = true;
            _mapSwitchLockRippleFired = false;
            _mapSwitchDurationMs = 820.0;
            _mapSwitchStartStamp = Stopwatch.GetTimestamp();
            _mapSwitchActive = true;
            _mapArcProgress = 0.0;
            TriggerMapRipple(false);
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void StartDestSwitchTransition(double newLat, double newLon, string newCity)
        {
            _destLat = newLat;
            _destLon = newLon;
            _destCity = newCity;

            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }

            ComputeRouteCameraTarget(_originLat, _originLon, newLat, newLon, w, h, false, out _swToCx, out _swToCy, out _swToLogScale);

            if (_mapSwitchActive && !_mapSwitchSwapped && !_mapRetractHoldAtOrigin && !_mapSwitchLaunchOnly)
            {
                ComputeMidOriginCameraTarget(_originLat, _originLon, _swFromLogScale, _swToLogScale, w, h, out _swMidCx, out _swMidCy, out _swMidLogScale);
                return;
            }

            _mapAnimActive = false;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = false;
            _mapTargetShowRoute = true;
            _swFromCx = _camCx;
            _swFromCy = _camCy;
            _swFromLogScale = _camLogScale;
            ComputeMidOriginCameraTarget(_originLat, _originLon, _swFromLogScale, _swToLogScale, w, h, out _swMidCx, out _swMidCy, out _swMidLogScale);

            _mapSwitchFromArc = Math.Max(0.20, _mapArcProgress);
            _mapSwitchSwapped = false;
            _mapSwitchLockRippleFired = false;
            _mapSwitchDurationMs = 1340.0;
            _mapSwitchStartStamp = Stopwatch.GetTimestamp();
            _mapSwitchActive = true;
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void StartMapCameraTransition(bool showRoute, bool animate, bool triggerLockRipple)
        {
            if (showRoute && (_mapSwitchActive || _mapRetractHoldAtOrigin))
            {
                _mapTargetShowRoute = true;
                if (!AnyVisualAnimRunning()) HookMapRendering(false);
                RenderRouteMap();
                return;
            }

            _mapTargetShowRoute = showRoute;
            _mapSwitchActive = false;
            _mapRetractHoldAtOrigin = false;
            _mapSwitchLaunchOnly = false;
            _mapSwitchSwapped = false;
            _dispDestLat = _destLat;
            _dispDestLon = _destLon;
            _dispDestCity = _destCity;

            double targetZoom = showRoute ? 1.0 : 0.0;
            double targetArc = showRoute ? 1.0 : 0.0;
            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !showRoute, out _camToCx, out _camToCy, out _camToLogScale);

            if (!_mapInitialSynced || !animate || !IsWindowActivelyShown())
            {
                _mapAnimActive = false;
                _mapRippleActive = false;
                _mapRippleProgress = 1.0;
                _mapCameraZoom = targetZoom;
                _mapArcProgress = targetArc;
                _camCx = _camToCx;
                _camCy = _camToCy;
                _camLogScale = _camToLogScale;
                _camInitialized = true;
                _mapInitialSynced = true;
                if (!AnyVisualAnimRunning()) HookMapRendering(false);
                RenderRouteMap();
                return;
            }

            if (_mapAnimActive && _mapAnimExpanding == showRoute)
            {
                RenderRouteMap();
                return;
            }

            if (Math.Abs(_mapCameraZoom - targetZoom) < 0.001 && Math.Abs(_mapArcProgress - targetArc) < 0.001)
            {
                _mapAnimActive = false;
                _mapCameraZoom = targetZoom;
                _mapArcProgress = targetArc;
                _camCx = _camToCx;
                _camCy = _camToCy;
                _camLogScale = _camToLogScale;
                _camInitialized = true;
                if (triggerLockRipple)
                {
                    TriggerMapRipple(true);
                }
                else if (!AnyVisualAnimRunning())
                {
                    HookMapRendering(false);
                }
                RenderRouteMap();
                return;
            }

            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, showRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }

            _camFromCx = _camCx;
            _camFromCy = _camCy;
            _camFromLogScale = _camLogScale;
            _mapAnimFromZoom = _mapCameraZoom;
            _mapAnimToZoom = targetZoom;
            _mapAnimFromArc = _mapArcProgress;
            _mapAnimToArc = targetArc;
            _mapAnimExpanding = showRoute;
            _mapAnimDurationMs = showRoute ? 1060.0 : 960.0;
            _mapAnimStartStamp = Stopwatch.GetTimestamp();
            _mapAnimActive = true;
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            HookMapRendering(true);
            RenderRouteMap();
        }

        private void OnMapRenderFrame(object sender, EventArgs e)
        {
            if (_allowClose || !IsWindowActivelyShown())
            {
                StopMapAnimTimer(true);
                return;
            }

            long nowStamp = Stopwatch.GetTimestamp();
            double freq = Math.Max(1.0, (double)Stopwatch.Frequency);
            bool mapSwitchFrame = _mapSwitchActive;

            if (_mapSwitchActive)
            {
                double elapsedMs = ((nowStamp - _mapSwitchStartStamp) * 1000.0) / freq;
                if (_mapRetractHoldAtOrigin)
                {
                    double p = Clamp01(elapsedMs / Math.Max(1.0, _mapSwitchDurationMs));
                    _mapArcProgress = Lerp(_mapSwitchFromArc, 0.0, EaseInOutCubic(p));
                    double epCam = EaseInOutQuint(p);
                    _camCx = Lerp(_swFromCx, _swMidCx, epCam);
                    _camCy = Lerp(_swFromCy, _swMidCy, epCam);
                    _camLogScale = Lerp(_swFromLogScale, _swMidLogScale, epCam);
                    _mapCameraZoom = Lerp(1.0, 0.55, epCam);
                    if (p >= 1.0 && !_mapSwitchSwapped)
                    {
                        _mapSwitchSwapped = true;
                        TriggerMapRipple(false);
                    }
                }
                else if (_mapSwitchLaunchOnly)
                {
                    double q = Clamp01(elapsedMs / Math.Max(1.0, _mapSwitchDurationMs));
                    double eqCam = EaseInOutQuint(Clamp01(q / 0.88));
                    double eqArc = EaseInOutCubic(Clamp01((q - 0.04) / 0.88));
                    _camCx = Lerp(_swMidCx, _swToCx, eqCam);
                    _camCy = Lerp(_swMidCy, _swToCy, eqCam);
                    _camLogScale = Lerp(_swMidLogScale, _swToLogScale, eqCam);
                    _mapArcProgress = eqArc;
                    _mapCameraZoom = Lerp(0.55, 1.0, eqCam);
                    if (eqArc >= 0.96 && !_mapSwitchLockRippleFired && _mapVisualMode == "on")
                    {
                        _mapSwitchLockRippleFired = true;
                        TriggerMapRipple(true);
                    }
                    if (q >= 1.0)
                    {
                        _mapSwitchActive = false;
                        _mapSwitchLaunchOnly = false;
                        _mapArcProgress = 1.0;
                        _mapCameraZoom = 1.0;
                        _camCx = _swToCx;
                        _camCy = _swToCy;
                        _camLogScale = _swToLogScale;
                    }
                }
                else
                {
                    const double retractFrac = 0.42;
                    double t = Clamp01(elapsedMs / Math.Max(1.0, _mapSwitchDurationMs));

                    if (t < retractFrac)
                    {
                        double p = Clamp01(t / retractFrac);
                        _mapArcProgress = Lerp(_mapSwitchFromArc, 0.0, EaseInOutCubic(p));
                        double epCam = EaseInOutQuint(p);
                        _camCx = Lerp(_swFromCx, _swMidCx, epCam);
                        _camCy = Lerp(_swFromCy, _swMidCy, epCam);
                        _camLogScale = Lerp(_swFromLogScale, _swMidLogScale, epCam);
                        _mapCameraZoom = Lerp(1.0, 0.55, epCam);
                    }
                    else
                    {
                        if (!_mapSwitchSwapped)
                        {
                            _mapSwitchSwapped = true;
                            _dispDestLat = _destLat;
                            _dispDestLon = _destLon;
                            _dispDestCity = _destCity;
                            TriggerMapRipple(false);
                        }
                        double q = Clamp01((t - retractFrac) / (1.0 - retractFrac));
                        double eqCam = EaseInOutQuint(Clamp01(q / 0.88));
                        double eqArc = EaseInOutCubic(Clamp01((q - 0.05) / 0.86));
                        _camCx = Lerp(_swMidCx, _swToCx, eqCam);
                        _camCy = Lerp(_swMidCy, _swToCy, eqCam);
                        _camLogScale = Lerp(_swMidLogScale, _swToLogScale, eqCam);
                        _mapArcProgress = eqArc;
                        _mapCameraZoom = Lerp(0.55, 1.0, eqCam);
                        if (eqArc >= 0.96 && !_mapSwitchLockRippleFired && _mapVisualMode == "on")
                        {
                            _mapSwitchLockRippleFired = true;
                            TriggerMapRipple(true);
                        }
                    }

                    if (t >= 1.0)
                    {
                        _mapSwitchActive = false;
                        _mapArcProgress = 1.0;
                        _mapCameraZoom = 1.0;
                        _camCx = _swToCx;
                        _camCy = _swToCy;
                        _camLogScale = _swToLogScale;
                    }
                }
            }
            else if (_mapAnimActive)
            {
                double elapsedMs = ((nowStamp - _mapAnimStartStamp) * 1000.0) / freq;
                double t = Clamp01(elapsedMs / Math.Max(1.0, _mapAnimDurationMs));

                if (_mapAnimExpanding)
                {
                    double ez = EaseInOutQuint(Clamp01(t / 0.80));
                    double ea = EaseInOutCubic(Clamp01((t - 0.10) / 0.78));
                    _mapCameraZoom = Lerp(_mapAnimFromZoom, _mapAnimToZoom, ez);
                    _mapArcProgress = Lerp(_mapAnimFromArc, _mapAnimToArc, ea);
                    _camCx = Lerp(_camFromCx, _camToCx, ez);
                    _camCy = Lerp(_camFromCy, _camToCy, ez);
                    _camLogScale = Lerp(_camFromLogScale, _camToLogScale, ez);
                    if (_mapArcProgress >= 0.96 && !_mapRippleActive && _mapAnimToArc > 0.5 && _mapVisualMode == "on")
                    {
                        TriggerMapRipple(true);
                    }
                }
                else
                {
                    double ea = EaseInOutCubic(Clamp01(t / 0.56));
                    double ez = EaseInOutQuint(Clamp01((t - 0.06) / 0.90));
                    _mapArcProgress = Lerp(_mapAnimFromArc, _mapAnimToArc, ea);
                    _mapCameraZoom = Lerp(_mapAnimFromZoom, _mapAnimToZoom, ez);
                    _camCx = Lerp(_camFromCx, _camToCx, ez);
                    _camCy = Lerp(_camFromCy, _camToCy, ez);
                    _camLogScale = Lerp(_camFromLogScale, _camToLogScale, ez);
                    if (t >= 0.76 && !_mapRippleActive && _mapAnimToZoom < 0.5)
                    {
                        TriggerMapRipple(false);
                    }
                }

                if (t >= 1.0)
                {
                    _mapAnimActive = false;
                    _mapCameraZoom = _mapAnimToZoom;
                    _mapArcProgress = _mapAnimToArc;
                    _camCx = _camToCx;
                    _camCy = _camToCy;
                    _camLogScale = _camToLogScale;
                }
            }

            if (_mapRippleActive)
            {
                double rElapsedMs = ((nowStamp - _mapRippleStartStamp) * 1000.0) / freq;
                double rt = Clamp01(rElapsedMs / Math.Max(1.0, _mapRippleDurationMs));
                _mapRippleProgress = rt;
                if (rt >= 1.0)
                {
                    _mapRippleActive = false;
                }
            }

            if (_mapColorBlendActive)
            {
                double cElapsedMs = ((nowStamp - _mapColorBlendStartStamp) * 1000.0) / freq;
                double ct = Clamp01(cElapsedMs / Math.Max(1.0, _mapColorBlendDurationMs));
                _mapColorCurrent = LerpColor(_mapColorFrom, _mapColorTo, EaseOutCubic(ct));
                if (ct >= 1.0)
                {
                    _mapColorCurrent = _mapColorTo;
                    _mapColorBlendActive = false;
                }
            }

            if (_mapConnectingPulseActive && !_mapAnimActive && _mapArcProgress > 0.95)
            {
                double pElapsedMs = ((nowStamp - _mapPulseStartStamp) * 1000.0) / freq;
                double phase = (pElapsedMs % 1350.0) / 1350.0;
                _mapPulseHeadU = EaseInOutCubic(phase);
            }
            else
            {
                _mapPulseHeadU = -1.0;
            }

            if (_powerOrbitActive || _powerOrbitOpacity > 0.005)
            {
                double dtSec = Math.Min(0.05, Math.Max(0.0, (nowStamp - _powerOrbitLastStamp) / freq));
                _powerOrbitLastStamp = nowStamp;
                _powerOrbitAngle = (_powerOrbitAngle + dtSec * 175.0) % 360.0;
                double targetOp = _powerOrbitActive ? 0.90 : 0.0;
                double step = Math.Min(1.0, dtSec * 7.5);
                _powerOrbitOpacity = Lerp(_powerOrbitOpacity, targetOp, step);
                if (!_powerOrbitActive && _powerOrbitOpacity < 0.01)
                {
                    _powerOrbitOpacity = 0.0;
                }
                if (_powerOrbitRotate != null) _powerOrbitRotate.Angle = _powerOrbitAngle;
                if (_powerOrbitCanvas != null) _powerOrbitCanvas.Opacity = _powerOrbitOpacity;
            }

            if (_powerPulseActive && _powerPulseRing != null && _powerPulseScale != null)
            {
                double pElapsed = ((nowStamp - _powerPulseStartStamp) * 1000.0) / freq;
                double pt = Clamp01(pElapsed / Math.Max(1.0, _powerPulseDurationMs));
                double pe = EaseOutQuint(pt);
                double pScale = Lerp(1.0, 1.66, pe);
                _powerPulseScale.ScaleX = pScale;
                _powerPulseScale.ScaleY = pScale;
                _powerPulseRing.Opacity = 0.62 * (1.0 - pt) * (1.0 - pt);
                if (pt >= 1.0)
                {
                    _powerPulseActive = false;
                    _powerPulseRing.Opacity = 0.0;
                }
            }

            if (_powerDetentActive && _powerBtnScale != null)
            {
                double dElapsed = ((nowStamp - _powerDetentStartStamp) * 1000.0) / freq;
                double dt = Clamp01(dElapsed / 340.0);
                double bump = 1.0 + 0.055 * Math.Sin(dt * Math.PI) * (1.0 - 0.35 * dt);
                _powerBtnScale.ScaleX = bump;
                _powerBtnScale.ScaleY = bump;
                if (dt >= 1.0)
                {
                    _powerDetentActive = false;
                    _powerBtnScale.ScaleX = 1.0;
                    _powerBtnScale.ScaleY = 1.0;
                }
            }

            if (_mapAnimActive || _mapSwitchActive || mapSwitchFrame || _mapRippleActive || _mapColorBlendActive || _mapConnectingPulseActive || _powerOrbitActive || _powerOrbitOpacity > 0.005)
            {
                RenderRouteMap();
            }

            double uiDt = Math.Min(0.032, Math.Max(0.001, (nowStamp - _uiAnimLastStamp) / freq));
            _uiAnimLastStamp = nowStamp;

            if (_tabSlideActive)
            {
                double tElapsed = ((nowStamp - _tabSlideStartStamp) * 1000.0) / freq;
                double tt = Clamp01(tElapsed / Math.Max(1.0, _tabSlideDurationMs));
                double eq = EaseOutQuint(tt);
                double fadeOut = 1.0 - EaseOutCubic(Clamp01(tt / 0.46));
                double fadeIn = EaseOutCubic(Clamp01((tt - 0.08) / 0.72));

                UIElement[] panels = new UIElement[] { _tabHomePanel, _tabAppsPanel, _tabSettingsPanel };
                TranslateTransform[] txList = new TranslateTransform[] { _tabHomeTranslate, _tabAppsTranslate, _tabSettingsTranslate };
                ScaleTransform[] scList = new ScaleTransform[] { _tabHomeScale, _tabAppsScale, _tabSettingsScale };

                if (_tabSlideFromIdx >= 0 && _tabSlideFromIdx <= 2 && _tabSlideFromIdx != _tabSlideToIdx)
                {
                    UIElement outP = panels[_tabSlideFromIdx];
                    TranslateTransform outTx = txList[_tabSlideFromIdx];
                    ScaleTransform outSc = scList[_tabSlideFromIdx];
                    if (outP != null) outP.Opacity = fadeOut;
                    if (outTx != null) outTx.X = Lerp(0.0, -56.0 * _tabSlideDir, eq);
                    if (outSc != null) { double s = Lerp(1.0, 0.986, eq); outSc.ScaleX = s; outSc.ScaleY = s; }
                }

                if (_tabSlideToIdx >= 0 && _tabSlideToIdx <= 2)
                {
                    UIElement inP = panels[_tabSlideToIdx];
                    TranslateTransform inTx = txList[_tabSlideToIdx];
                    ScaleTransform inSc = scList[_tabSlideToIdx];
                    if (inP != null) inP.Opacity = fadeIn;
                    if (inTx != null) inTx.X = Lerp(52.0 * _tabSlideDir, 0.0, eq);
                    if (inSc != null) { double s = Lerp(0.986, 1.0, eq); inSc.ScaleX = s; inSc.ScaleY = s; }

                    if (_tabSlideToIdx == 1 && _appsListStack != null)
                    {
                        int rCount = 0;
                        for (int ci = 0; ci < _appsListStack.Children.Count && rCount < 8; ci++)
                        {
                            Border rWrap = _appsListStack.Children[ci] as Border;
                            if (rWrap == null || rWrap.Height == 1.0) continue;
                            TranslateTransform rtx = rWrap.RenderTransform as TranslateTransform;
                            double rowStart = rCount * 0.045;
                            double rt = Clamp01((tt - rowStart) / Math.Max(0.25, 0.85 - rowStart));
                            double req = EaseOutQuint(rt);
                            rWrap.Opacity = Lerp(0.20, 1.0, req);
                            if (rtx != null) rtx.Y = Lerp(10.0, 0.0, req);
                            rCount++;
                        }
                    }
                }

                if (tt >= 1.0)
                {
                    _tabSlideActive = false;
                    if (_tabSlideFromIdx >= 0 && _tabSlideFromIdx <= 2 && _tabSlideFromIdx != _tabSlideToIdx && panels[_tabSlideFromIdx] != null)
                    {
                        ClearPanelGpuCache(panels[_tabSlideFromIdx]);
                        ResetTabPanelTransform(panels[_tabSlideFromIdx], txList[_tabSlideFromIdx], scList[_tabSlideFromIdx]);
                        panels[_tabSlideFromIdx].Visibility = Visibility.Collapsed;
                    }
                    if (_tabSlideToIdx >= 0 && _tabSlideToIdx <= 2)
                    {
                        ClearPanelGpuCache(panels[_tabSlideToIdx]);
                        ResetTabPanelTransform(panels[_tabSlideToIdx], txList[_tabSlideToIdx], scList[_tabSlideToIdx]);
                        if (_tabSlideToIdx == 1 && _appsListStack != null)
                        {
                            for (int ci = 0; ci < _appsListStack.Children.Count; ci++)
                            {
                                Border rWrap = _appsListStack.Children[ci] as Border;
                                if (rWrap == null || rWrap.Height == 1.0) continue;
                                rWrap.Opacity = 1.0;
                                TranslateTransform rtx = rWrap.RenderTransform as TranslateTransform;
                                if (rtx != null) rtx.Y = 0.0;
                            }
                        }
                    }
                }
            }

            if (_tabPillSpringActive && _tabIndicatorTranslate != null)
            {
                double remDt = uiDt;
                while (remDt > 0.0001)
                {
                    double stepDt = Math.Min(0.012, remDt);
                    double force = 470.0 * (_tabPillTargetX - _tabPillX) - 34.0 * _tabPillVel;
                    _tabPillVel += force * stepDt;
                    _tabPillX += _tabPillVel * stepDt;
                    remDt -= stepDt;
                }
                _tabIndicatorTranslate.X = _tabPillX;
                if (_tabIndicatorScale != null)
                {
                    double stretch = 1.0 + Math.Min(0.085, Math.Abs(_tabPillVel) * 0.00018);
                    _tabIndicatorScale.ScaleX = stretch;
                }
                if (Math.Abs(_tabPillTargetX - _tabPillX) < 0.12 && Math.Abs(_tabPillVel) < 1.2)
                {
                    _tabPillX = _tabPillTargetX;
                    _tabPillVel = 0.0;
                    _tabIndicatorTranslate.X = _tabPillTargetX;
                    if (_tabIndicatorScale != null) _tabIndicatorScale.ScaleX = 1.0;
                    _tabPillSpringActive = false;
                }
            }

            if (_tabTextBlendActive)
            {
                double bElapsed = ((nowStamp - _tabTextBlendStartStamp) * 1000.0) / freq;
                double bt = Clamp01(bElapsed / 240.0);
                double be = EaseOutCubic(bt);
                WpfColor activeC = ColorFromHex("#DEDAD2");
                WpfColor inactiveC = ColorFromHex("#6E7278");
                if (_tabHomeTextBrush != null) _tabHomeTextBrush.Color = LerpColor(inactiveC, activeC, (_activeTabIndex == 0) ? be : (1.0 - be));
                if (_tabAppsTextBrush != null) _tabAppsTextBrush.Color = LerpColor(inactiveC, activeC, (_activeTabIndex == 1) ? be : (1.0 - be));
                if (_tabSettingsTextBrush != null) _tabSettingsTextBrush.Color = LerpColor(inactiveC, activeC, (_activeTabIndex == 2) ? be : (1.0 - be));
                if (bt >= 1.0)
                {
                    if (_tabHomeTextBrush != null) _tabHomeTextBrush.Color = (_activeTabIndex == 0) ? activeC : inactiveC;
                    if (_tabAppsTextBrush != null) _tabAppsTextBrush.Color = (_activeTabIndex == 1) ? activeC : inactiveC;
                    if (_tabSettingsTextBrush != null) _tabSettingsTextBrush.Color = (_activeTabIndex == 2) ? activeC : inactiveC;
                    _tabTextBlendActive = false;
                }
            }

            if (_popoverAnimActive && _popoverLayer != null && _popoverCard != null)
            {
                double pElapsed = ((nowStamp - _popoverAnimStartStamp) * 1000.0) / freq;
                double durMs = _popoverAnimatingOpen ? 270.0 : 175.0;
                double pt = Clamp01(pElapsed / durMs);
                double pe = _popoverAnimatingOpen ? EaseOutQuint(pt) : EaseOutCubic(pt);
                double slideOffset = _popoverOpensUpward ? 12.0 : -12.0;

                if (_popoverAnimatingOpen)
                {
                    if (_popoverBackdrop != null) _popoverBackdrop.Opacity = EaseOutCubic(Clamp01(pt / 0.72));
                    _popoverCard.Opacity = EaseOutCubic(Clamp01(pt / 0.65));
                    if (_popoverScale != null) { double s = Lerp(0.93, 1.0, pe); _popoverScale.ScaleX = s; _popoverScale.ScaleY = s; }
                    if (_popoverTranslate != null) _popoverTranslate.Y = Lerp(slideOffset, 0.0, pe);
                }
                else
                {
                    if (_popoverBackdrop != null) _popoverBackdrop.Opacity = 1.0 - pe;
                    _popoverCard.Opacity = 1.0 - pe;
                    if (_popoverScale != null) { double s = Lerp(1.0, 0.94, pe); _popoverScale.ScaleX = s; _popoverScale.ScaleY = s; }
                    if (_popoverTranslate != null) _popoverTranslate.Y = Lerp(0.0, slideOffset * 0.65, pe);
                }

                if (pt >= 1.0)
                {
                    _popoverAnimActive = false;
                    ClearPanelGpuCache(_popoverCard);
                    if (!_popoverAnimatingOpen)
                    {
                        _popoverLayer.Visibility = Visibility.Collapsed;
                        _popoverVisible = false;
                        _popoverHoverPillSpringActive = false;
                        _popoverHoverPillVisible = false;
                        _popoverPillOpacity = 0.0;
                        if (_popoverHoverPill != null) _popoverHoverPill.Opacity = 0.0;
                        if (_popoverItemsHost != null) _popoverItemsHost.Children.Clear();
                    }
                }
            }

            if (_popoverVisible && (_popoverHoverPillSpringActive ||
                (_popoverHoverPillVisible && _popoverPillOpacity < 0.99) ||
                (!_popoverHoverPillVisible && _popoverPillOpacity > 0.01)))
            {
                double targetOp = _popoverHoverPillVisible ? 1.0 : 0.0;
                double opStep = Math.Min(1.0, uiDt * 14.0);
                _popoverPillOpacity = Lerp(_popoverPillOpacity, targetOp, opStep);
                if (Math.Abs(_popoverPillOpacity - targetOp) < 0.01) _popoverPillOpacity = targetOp;

                double remDt = uiDt;
                while (remDt > 0.0001)
                {
                    double stepDt = Math.Min(0.012, remDt);
                    double force = 560.0 * (_popoverPillTargetY - _popoverPillY) - 36.0 * _popoverPillVel;
                    _popoverPillVel += force * stepDt;
                    _popoverPillY += _popoverPillVel * stepDt;
                    remDt -= stepDt;
                }
                if (_popoverHoverPill != null) _popoverHoverPill.Opacity = _popoverPillOpacity;
                if (_popoverPillTranslate != null) _popoverPillTranslate.Y = _popoverPillY;
                if (Math.Abs(_popoverPillTargetY - _popoverPillY) < 0.12 && Math.Abs(_popoverPillVel) < 1.5)
                {
                    _popoverPillY = _popoverPillTargetY;
                    _popoverPillVel = 0.0;
                    if (_popoverPillTranslate != null) _popoverPillTranslate.Y = _popoverPillTargetY;
                    _popoverHoverPillSpringActive = false;
                }
            }

            if (_updateProgAnimActive && _updateProgFillScale != null)
            {
                double diff = _updateProgTarget - _updateProgCurrent;
                double step = Math.Min(1.0, uiDt * 10.5);
                _updateProgCurrent += diff * step;
                if (Math.Abs(diff) < 0.15)
                {
                    _updateProgCurrent = _updateProgTarget;
                    _updateProgAnimActive = false;
                }
                _updateProgFillScale.ScaleX = Clamp01(_updateProgCurrent / 100.0);
                if (_updateProgressPctText != null)
                {
                    _updateProgressPctText.Text = Math.Round(_updateProgCurrent) + "%";
                }
            }

            if (!AnyVisualAnimRunning())
            {
                HookMapRendering(false);
            }
        }

        private static void FitMercatorBoundsAspect(ref double minLon, ref double maxLon, ref double minMercY, ref double maxMercY, double w, double h)
        {
            double lonSpan = maxLon - minLon;
            double mercSpan = maxMercY - minMercY;
            double targetRatio = w / Math.Max(1.0, h);
            double currentRatio = (lonSpan * Math.PI / 180.0) / Math.Max(0.001, mercSpan);
            if (currentRatio < targetRatio)
            {
                double desiredLonSpan = (mercSpan * targetRatio) * 180.0 / Math.PI;
                double cLon = (minLon + maxLon) * 0.5;
                minLon = cLon - desiredLonSpan * 0.5;
                maxLon = cLon + desiredLonSpan * 0.5;
            }
            else if (currentRatio > targetRatio)
            {
                double desiredMercSpan = (lonSpan * Math.PI / 180.0) / targetRatio;
                double cMerc = (minMercY + maxMercY) * 0.5;
                minMercY = cMerc - desiredMercSpan * 0.5;
                maxMercY = cMerc + desiredMercSpan * 0.5;
            }
        }

        private static System.Windows.Point GeoToCanonicalWorld(double lat, double lon)
        {
            double x = ((lon + 180.0) / 360.0) * MapWorldWidth;
            double m = MercatorY(lat);
            double y = (1.0 - ((m - MapWorldMinMercY) / Math.Max(0.001, MapWorldMaxMercY - MapWorldMinMercY))) * MapWorldHeight;
            return new System.Windows.Point(x, y);
        }

        private static void ComputeRouteCameraTarget(double origLat, double origLon, double destLat, double destLon, double viewW, double viewH, bool zoomedInOrigin, out double outCx, out double outCy, out double outLogScale)
        {
            double w = Math.Max(60.0, viewW);
            double h = Math.Max(60.0, viewH);
            if (zoomedInOrigin)
            {
                double scale = w / ((16.0 / 360.0) * MapWorldWidth);
                System.Windows.Point op = GeoToCanonicalWorld(origLat, origLon);
                outCx = op.X;
                outCy = op.Y + (h * 0.06) / scale;
                outLogScale = Math.Log(Math.Max(0.05, scale));
                return;
            }

            bool isEuropeView = (origLon >= -12.0 && origLon <= 58.0 && origLat >= 35.0 && origLat <= 71.0 &&
                                 destLon >= -12.0 && destLon <= 58.0 && destLat >= 35.0 && destLat <= 71.0);
            double ovMinLon;
            double ovMaxLon;
            double ovMinLat;
            double ovMaxLat;
            if (isEuropeView)
            {
                ovMinLon = 3.0;
                ovMaxLon = 55.0;
                ovMinLat = 40.5;
                ovMaxLat = 67.5;

                double loLon = Math.Min(origLon, destLon) - 8.0;
                double hiLon = Math.Max(origLon, destLon) + 8.0;
                double loLat = Math.Min(origLat, destLat) - 5.5;
                double hiLat = Math.Max(origLat, destLat) + 5.5;

                if (loLon < ovMinLon) ovMinLon = Math.Max(-18.0, loLon);
                if (hiLon > ovMaxLon) ovMaxLon = Math.Min(75.0, hiLon);
                if (loLat < ovMinLat) ovMinLat = Math.Max(30.0, loLat);
                if (hiLat > ovMaxLat) ovMaxLat = Math.Min(75.0, hiLat);
            }
            else
            {
                double rawMinLon = Math.Min(origLon, destLon);
                double rawMaxLon = Math.Max(origLon, destLon);
                double rawMinLat = Math.Min(origLat, destLat);
                double rawMaxLat = Math.Max(origLat, destLat);
                double lonSpan = Math.Max(22.0, rawMaxLon - rawMinLon);
                double latSpan = Math.Max(14.0, rawMaxLat - rawMinLat);
                double lonPad = Math.Max(14.0, lonSpan * 0.28);
                double latPadBot = Math.Max(12.0, latSpan * 0.34);
                double latPadTop = Math.Max(10.0, latSpan * 0.28);

                ovMinLon = Math.Max(-176.0, rawMinLon - lonPad);
                ovMaxLon = Math.Min(176.0, rawMaxLon + lonPad);
                ovMinLat = Math.Max(-58.0, rawMinLat - latPadBot);
                ovMaxLat = Math.Min(78.0, rawMaxLat + latPadTop);
            }

            System.Windows.Point pBL = GeoToCanonicalWorld(ovMinLat, ovMinLon);
            System.Windows.Point pTR = GeoToCanonicalWorld(ovMaxLat, ovMaxLon);
            double boxW = Math.Max(1.0, Math.Abs(pTR.X - pBL.X));
            double boxH = Math.Max(1.0, Math.Abs(pBL.Y - pTR.Y));
            double fitScale = Math.Min(w / boxW, h / boxH);
            outCx = (pBL.X + pTR.X) * 0.5;
            outCy = (pBL.Y + pTR.Y) * 0.5;
            outLogScale = Math.Log(Math.Max(0.05, fitScale));
        }

        private static void ComputeMidOriginCameraTarget(double origLat, double origLon, double fromLogScale, double toLogScale, double viewW, double viewH, out double outCx, out double outCy, out double outLogScale)
        {
            double w = Math.Max(60.0, viewW);
            double h = Math.Max(60.0, viewH);
            double breatheCap = Math.Log(w / ((24.0 / 360.0) * MapWorldWidth));
            double maxInCap = Math.Log(w / ((18.0 / 360.0) * MapWorldWidth));
            double minOutFloor = Math.Min(fromLogScale, toLogScale) - 0.10;
            double desiredLog = Math.Min(Math.Max(fromLogScale, toLogScale) + 0.30, breatheCap);
            outLogScale = Math.Max(minOutFloor, Math.Min(maxInCap, desiredLog));
            double midScale = Math.Exp(outLogScale);
            System.Windows.Point op = GeoToCanonicalWorld(origLat, origLon);
            outCx = op.X;
            outCy = op.Y + (h * 0.04) / Math.Max(0.05, midScale);
        }

        public void SetPreviewRouteGeo(double origLat, double origLon, string origCity, double destLat, double destLon, string destCity)
        {
            _originLat = origLat;
            _originLon = origLon;
            _originCity = origCity ?? "";
            _destLat = destLat;
            _destLon = destLon;
            _destCity = destCity ?? "";
            _dispDestLat = _destLat;
            _dispDestLon = _destLon;
            _dispDestCity = _destCity;
            _hasOriginGeo = true;
            _mapTargetShowRoute = true;
            _mapSwitchActive = false;
            _mapVisualMode = "on";
            _mapCameraZoom = 1.0;
            _mapArcProgress = 1.0;
            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, false, out _camCx, out _camCy, out _camLogScale);
            _camInitialized = true;
            RenderRouteMap();
        }

        public void SetPreviewSwitchFrame(double origLat, double origLon, string origCity, double oldLat, double oldLon, string oldCity, double newLat, double newLon, string newCity, double normT)
        {
            _originLat = origLat;
            _originLon = origLon;
            _originCity = origCity ?? "";
            _destLat = newLat;
            _destLon = newLon;
            _destCity = newCity ?? "";
            _hasOriginGeo = true;
            _mapTargetShowRoute = true;
            _mapVisualMode = "on";

            double w = (_mapCanvas != null && _mapCanvas.ActualWidth > 60.0) ? _mapCanvas.ActualWidth : 394.0;
            double h = (_mapCanvas != null && _mapCanvas.ActualHeight > 60.0) ? _mapCanvas.ActualHeight : 170.0;
            double fCx, fCy, fLs, tCx, tCy, tLs, mCx, mCy, mLs;
            ComputeRouteCameraTarget(origLat, origLon, oldLat, oldLon, w, h, false, out fCx, out fCy, out fLs);
            ComputeRouteCameraTarget(origLat, origLon, newLat, newLon, w, h, false, out tCx, out tCy, out tLs);
            ComputeMidOriginCameraTarget(origLat, origLon, fLs, tLs, w, h, out mCx, out mCy, out mLs);

            const double retractFrac = 0.42;
            double t = Clamp01(normT);
            _mapRippleActive = false;
            _mapRippleProgress = 1.0;
            _mapSwitchActive = (t < 1.0);
            _mapSwitchSwapped = (t >= retractFrac);

            if (t < retractFrac)
            {
                _dispDestLat = oldLat;
                _dispDestLon = oldLon;
                _dispDestCity = oldCity ?? "";
                double p = Clamp01(t / retractFrac);
                _mapArcProgress = Lerp(1.0, 0.0, EaseInOutCubic(p));
                double epCam = EaseInOutQuint(p);
                _camCx = Lerp(fCx, mCx, epCam);
                _camCy = Lerp(fCy, mCy, epCam);
                _camLogScale = Lerp(fLs, mLs, epCam);
                _mapCameraZoom = Lerp(1.0, 0.55, epCam);
            }
            else
            {
                _dispDestLat = newLat;
                _dispDestLon = newLon;
                _dispDestCity = newCity ?? "";
                double q = Clamp01((t - retractFrac) / (1.0 - retractFrac));
                double eqCam = EaseInOutQuint(Clamp01(q / 0.88));
                double eqArc = EaseInOutCubic(Clamp01((q - 0.05) / 0.86));
                _camCx = Lerp(mCx, tCx, eqCam);
                _camCy = Lerp(mCy, tCy, eqCam);
                _camLogScale = Lerp(mLs, tLs, eqCam);
                _mapArcProgress = eqArc;
                _mapCameraZoom = Lerp(0.55, 1.0, eqCam);
                if (t < 0.56)
                {
                    _mapRippleActive = true;
                    _mapRippleOnDest = false;
                    _mapRippleProgress = 0.25 + (t - retractFrac) * 2.5;
                }
            }
            _camInitialized = true;
            RenderRouteMap();
        }

        private void EnsureMapWorldGeometry(double w, double h)
        {
            _ovW = w;
            _ovH = h;
            if (_mapCanonicalBuilt)
            {
                return;
            }

            if (_mapWorldLayer != null)
            {
                _mapWorldLayer.Width = MapWorldWidth;
                _mapWorldLayer.Height = MapWorldHeight;
            }

            if (_mapGridPath != null)
            {
                StreamGeometry gridGeom = new StreamGeometry();
                using (StreamGeometryContext ctx = gridGeom.Open())
                {
                    for (double gLon = -170.0; gLon <= 170.0; gLon += 10.0)
                    {
                        double gx = ((gLon + 180.0) / 360.0) * MapWorldWidth;
                        ctx.BeginFigure(new System.Windows.Point(gx, 0.0), false, false);
                        ctx.LineTo(new System.Windows.Point(gx, MapWorldHeight), true, false);
                    }
                    for (double gLat = -50.0; gLat <= 75.0; gLat += 10.0)
                    {
                        System.Windows.Point gp = GeoToCanonicalWorld(gLat, 0.0);
                        if (gp.Y <= 1.0 || gp.Y >= MapWorldHeight - 1.0) continue;
                        ctx.BeginFigure(new System.Windows.Point(0.0, gp.Y), false, false);
                        ctx.LineTo(new System.Windows.Point(MapWorldWidth, gp.Y), true, false);
                    }
                }
                gridGeom.Freeze();
                _mapGridPath.Data = gridGeom;
            }

            if (_mapLandPath != null)
            {
                StreamGeometry landGeom = new StreamGeometry();
                using (StreamGeometryContext ctx = landGeom.Open())
                {
                    for (int r = 0; r < _coastLandRings.Length; r++)
                    {
                        double[,] ring = _coastLandRings[r];
                        int n = ring.GetLength(0);
                        if (n < 3) continue;
                        ctx.BeginFigure(GeoToCanonicalWorld(ring[0, 0], ring[0, 1]), true, true);
                        for (int i = 1; i < n; i++)
                        {
                            ctx.LineTo(GeoToCanonicalWorld(ring[i, 0], ring[i, 1]), true, false);
                        }
                    }
                }
                landGeom.Freeze();
                _mapLandPath.Data = landGeom;
            }

            if (_mapSeaCutoutPath != null)
            {
                StreamGeometry seaGeom = new StreamGeometry();
                using (StreamGeometryContext ctx = seaGeom.Open())
                {
                    for (int r = 0; r < _seaCutoutRings.Length; r++)
                    {
                        double[,] ring = _seaCutoutRings[r];
                        int n = ring.GetLength(0);
                        if (n < 3) continue;
                        ctx.BeginFigure(GeoToCanonicalWorld(ring[0, 0], ring[0, 1]), true, true);
                        for (int i = 1; i < n; i++)
                        {
                            ctx.LineTo(GeoToCanonicalWorld(ring[i, 0], ring[i, 1]), true, false);
                        }
                    }
                }
                seaGeom.Freeze();
                _mapSeaCutoutPath.Data = seaGeom;
            }

            _mapCanonicalBuilt = true;
        }

        private void RenderRouteMap()
        {
            if (_mapCanvas == null) return;
            double w = _mapCanvas.ActualWidth;
            double h = _mapCanvas.ActualHeight;
            if (w < 60.0) w = 394.0;
            if (h < 60.0) h = 170.0;

            EnsureMapWorldGeometry(w, h);

            if (!_camInitialized)
            {
                ComputeRouteCameraTarget(_originLat, _originLon, _dispDestLat, _dispDestLon, w, h, !_mapTargetShowRoute, out _camCx, out _camCy, out _camLogScale);
                _camInitialized = true;
            }

            double z = Clamp01(_mapCameraZoom);
            double scale = Math.Exp(_camLogScale);
            double tx = w * 0.50 - _camCx * scale;
            double ty = h * 0.50 - _camCy * scale;

            if (_mapWorldScale != null)
            {
                _mapWorldScale.ScaleX = scale;
                _mapWorldScale.ScaleY = scale;
            }
            if (_mapWorldTranslate != null)
            {
                _mapWorldTranslate.X = tx;
                _mapWorldTranslate.Y = ty;
            }

            double strokeComp = Math.Max(0.18, Math.Min(4.5, scale));
            if (_mapLandPath != null) _mapLandPath.StrokeThickness = 0.85 / strokeComp;
            if (_mapSeaCutoutPath != null) _mapSeaCutoutPath.StrokeThickness = 0.85 / strokeComp;
            if (_mapGridPath != null) _mapGridPath.StrokeThickness = 0.55 / strokeComp;

            System.Windows.Point wOrig = GeoToCanonicalWorld(_originLat, _originLon);
            System.Windows.Point wDest = GeoToCanonicalWorld(_dispDestLat, _dispDestLon);
            System.Windows.Point pOrig = new System.Windows.Point(wOrig.X * scale + tx, wOrig.Y * scale + ty);
            System.Windows.Point pDest = new System.Windows.Point(wDest.X * scale + tx, wDest.Y * scale + ty);

            double dx = pDest.X - pOrig.X;
            double dy = pDest.Y - pOrig.Y;
            double dist = Math.Sqrt(dx * dx + dy * dy);
            double lift = Math.Max(16.0, Math.Min(42.0, dist * 0.24));
            double nx = -dy;
            double ny = dx;
            double nLen = Math.Sqrt(nx * nx + ny * ny);
            if (nLen > 0.001)
            {
                nx /= nLen;
                ny /= nLen;
                if (ny > 0) { nx = -nx; ny = -ny; }
            }
            else
            {
                nx = 0; ny = -1;
            }
            System.Windows.Point ctrl = new System.Windows.Point(
                (pOrig.X + pDest.X) * 0.5 + nx * lift,
                (pOrig.Y + pDest.Y) * 0.5 + ny * lift);
            ctrl.Y = Math.Max(8.0, ctrl.Y);

            bool isOn = (_mapVisualMode == "on");
            bool isTrans = (_mapVisualMode == "transition" || _mapVisualMode == "starting");
            double arcU = Clamp01(_mapArcProgress);

            if (_mapArcBrush != null) _mapArcBrush.Color = _mapColorCurrent;
            if (_mapArcGlowBrush != null) _mapArcGlowBrush.Color = WpfColor.FromArgb(42, _mapColorCurrent.R, _mapColorCurrent.G, _mapColorCurrent.B);
            WpfColor headCol = LerpColor(_mapColorCurrent, ColorFromHex("#EFECE4"), isOn ? 0.52 : 0.40);
            if (_mapArcHeadBrush != null) _mapArcHeadBrush.Color = headCol;

            if (arcU > 0.005)
            {
                System.Windows.Point pCur;
                Geometry arcGeom = BuildQuadSubArcGeometry(pOrig, ctrl, pDest, 0.0, arcU, out pCur);

                if (_mapArcPath != null)
                {
                    _mapArcPath.Data = arcGeom;
                    _mapArcPath.Visibility = Visibility.Visible;
                    _mapArcPath.StrokeThickness = isOn ? 1.85 : 1.50;
                    _mapArcPath.StrokeDashArray = null;
                    _mapArcPath.Opacity = isOn ? 1.0 : (isTrans ? 0.90 : 0.72);
                }
                if (_mapArcGlowPath != null)
                {
                    _mapArcGlowPath.Data = arcGeom;
                    _mapArcGlowPath.Visibility = Visibility.Visible;
                    _mapArcGlowPath.Opacity = arcU * (isOn ? 1.0 : 0.65);
                }

                bool travelingPulse = (_mapPulseHeadU >= 0.0);
                double cometU1 = travelingPulse ? Clamp01(_mapPulseHeadU) : arcU;
                double cometSpan = travelingPulse ? 0.22 : 0.16;
                double cometU0 = Math.Max(0.0, cometU1 - cometSpan);
                double tipAlpha = travelingPulse
                    ? Clamp01(Math.Min(cometU1 / 0.12, (1.0 - cometU1) / 0.14))
                    : Clamp01(Math.Min(arcU / 0.10, (1.0 - arcU) / 0.12));

                if (cometU1 > 0.02 && tipAlpha > 0.01)
                {
                    System.Windows.Point cometTip;
                    Geometry headGeom = BuildQuadSubArcGeometry(pOrig, ctrl, pDest, cometU0, cometU1, out cometTip);
                    if (_mapArcHeadPath != null)
                    {
                        _mapArcHeadPath.Data = headGeom;
                        _mapArcHeadPath.Visibility = Visibility.Visible;
                        _mapArcHeadPath.Opacity = tipAlpha * (travelingPulse ? 0.85 : 0.95);
                    }
                    if (_mapArcTipHalo != null && _txArcTipHalo != null && _scArcTipHalo != null)
                    {
                        _mapArcTipHalo.Fill = isOn ? (WpfBrush)_mapTipGlowSage : (isTrans ? (WpfBrush)_mapTipGlowSand : (WpfBrush)_mapTipGlowAsh);
                        _mapArcTipHalo.Opacity = tipAlpha;
                        double haloSc = 0.85 + 0.25 * tipAlpha;
                        _scArcTipHalo.ScaleX = haloSc;
                        _scArcTipHalo.ScaleY = haloSc;
                        _txArcTipHalo.X = cometTip.X - 11.0;
                        _txArcTipHalo.Y = cometTip.Y - 11.0;
                    }
                    if (_mapArcTipDot != null && _txArcTipDot != null && _scArcTipDot != null)
                    {
                        if (_mapArcTipCoreBrush != null) _mapArcTipCoreBrush.Color = headCol;
                        _mapArcTipDot.Opacity = tipAlpha;
                        double dotSc = 0.85 + 0.25 * tipAlpha;
                        _scArcTipDot.ScaleX = dotSc;
                        _scArcTipDot.ScaleY = dotSc;
                        _txArcTipDot.X = cometTip.X - 2.6;
                        _txArcTipDot.Y = cometTip.Y - 2.6;
                    }
                }
                else
                {
                    if (_mapArcHeadPath != null) _mapArcHeadPath.Visibility = Visibility.Collapsed;
                    if (_mapArcTipHalo != null) _mapArcTipHalo.Opacity = 0.0;
                    if (_mapArcTipDot != null) _mapArcTipDot.Opacity = 0.0;
                }
            }
            else
            {
                if (_mapArcPath != null) _mapArcPath.Visibility = Visibility.Collapsed;
                if (_mapArcGlowPath != null) _mapArcGlowPath.Visibility = Visibility.Collapsed;
                if (_mapArcHeadPath != null) _mapArcHeadPath.Visibility = Visibility.Collapsed;
                if (_mapArcTipHalo != null) _mapArcTipHalo.Opacity = 0.0;
                if (_mapArcTipDot != null) _mapArcTipDot.Opacity = 0.0;
            }

            if (_mapOriginHalo != null && _txOriginHalo != null && _scOriginHalo != null)
            {
                double haloAlpha = Clamp01(1.0 - z * 1.45);
                double origSc = 0.82 + 0.26 * (1.0 - z);
                _mapOriginHalo.Opacity = haloAlpha;
                _scOriginHalo.ScaleX = origSc;
                _scOriginHalo.ScaleY = origSc;
                _txOriginHalo.X = pOrig.X - 8.5;
                _txOriginHalo.Y = pOrig.Y - 8.5;
            }
            if (_mapOriginDot != null && _txOriginDot != null)
            {
                _mapOriginDot.Fill = BrushFromHex(isOn ? "#DEDAD2" : "#B8B4AC");
                _txOriginDot.X = pOrig.X - 3.2;
                _txOriginDot.Y = pOrig.Y - 3.2;
            }

            double destFade;
            double destHaloAlpha;
            if (_mapSwitchActive)
            {
                destFade = _mapSwitchSwapped
                    ? Clamp01((_mapArcProgress - 0.50) / 0.42)
                    : Clamp01((_mapArcProgress - 0.12) / 0.55);
                destHaloAlpha = _mapSwitchSwapped
                    ? Clamp01((_mapArcProgress - 0.72) / 0.28)
                    : destFade;
            }
            else
            {
                destFade = Clamp01((z - 0.74) / 0.24);
                destHaloAlpha = isOn
                    ? Clamp01((arcU - 0.72) / 0.28)
                    : (isTrans ? Clamp01((arcU - 0.50) / 0.50) : 0.0);
            }

            if (_mapDestHalo != null && _txDestHalo != null && _scDestHalo != null)
            {
                _mapDestHalo.Fill = BrushFromHex(isOn ? "#347C9E89" : (isTrans ? "#2EC2A679" : "#00000000"));
                _mapDestHalo.Opacity = destHaloAlpha * destFade;
                double dSc = 0.72 + 0.34 * destHaloAlpha;
                _scDestHalo.ScaleX = dSc;
                _scDestHalo.ScaleY = dSc;
                _txDestHalo.X = pDest.X - 8.5;
                _txDestHalo.Y = pDest.Y - 8.5;
            }
            if (_mapDestDot != null && _txDestDot != null && _scDestDot != null)
            {
                _mapDestDot.Fill = BrushFromHex(isOn ? "#A8C4B2" : (isTrans ? "#D8C3A0" : "#6E7278"));
                _mapDestDot.Opacity = destFade;
                double dotPop = 1.0 + (_mapRippleActive && _mapRippleOnDest ? 0.22 * Math.Sin(Clamp01(_mapRippleProgress * 1.8) * Math.PI) : 0.0);
                _scDestDot.ScaleX = dotPop;
                _scDestDot.ScaleY = dotPop;
                _txDestDot.X = pDest.X - 3.6;
                _txDestDot.Y = pDest.Y - 3.6;
            }

            if (_mapDestRipple != null && _txDestRipple1 != null && _scDestRipple1 != null)
            {
                if (_mapRippleActive && _mapRippleOnDest)
                {
                    double rp1 = EaseOutQuint(_mapRippleProgress);
                    double s1 = Lerp(0.24, 1.05, rp1);
                    _scDestRipple1.ScaleX = s1;
                    _scDestRipple1.ScaleY = s1;
                    _mapDestRipple.Opacity = 0.62 * (1.0 - _mapRippleProgress) * destFade;
                    _txDestRipple1.X = pDest.X - 16.0;
                    _txDestRipple1.Y = pDest.Y - 16.0;
                }
                else
                {
                    _mapDestRipple.Opacity = 0.0;
                }
            }
            if (_mapDestRipple2 != null && _txDestRipple2 != null && _scDestRipple2 != null)
            {
                if (_mapRippleActive && _mapRippleOnDest && _mapRippleProgress > 0.18)
                {
                    double t2 = Clamp01((_mapRippleProgress - 0.18) / 0.82);
                    double rp2 = EaseOutQuint(t2);
                    double s2 = Lerp(0.24, 0.90, rp2);
                    _scDestRipple2.ScaleX = s2;
                    _scDestRipple2.ScaleY = s2;
                    _mapDestRipple2.Opacity = 0.38 * (1.0 - t2) * destFade;
                    _txDestRipple2.X = pDest.X - 16.0;
                    _txDestRipple2.Y = pDest.Y - 16.0;
                }
                else
                {
                    _mapDestRipple2.Opacity = 0.0;
                }
            }

            if (_mapOriginRipple != null && _txOriginRipple1 != null && _scOriginRipple1 != null)
            {
                if (_mapRippleActive && !_mapRippleOnDest)
                {
                    double rp1 = EaseOutQuint(_mapRippleProgress);
                    double s1 = Lerp(0.22, 0.92, rp1);
                    _scOriginRipple1.ScaleX = s1;
                    _scOriginRipple1.ScaleY = s1;
                    _mapOriginRipple.Opacity = 0.48 * (1.0 - _mapRippleProgress);
                    _txOriginRipple1.X = pOrig.X - 16.0;
                    _txOriginRipple1.Y = pOrig.Y - 16.0;
                }
                else
                {
                    _mapOriginRipple.Opacity = 0.0;
                }
            }
            if (_mapOriginRipple2 != null && _txOriginRipple2 != null && _scOriginRipple2 != null)
            {
                if (_mapRippleActive && !_mapRippleOnDest && _mapRippleProgress > 0.18)
                {
                    double t2 = Clamp01((_mapRippleProgress - 0.18) / 0.82);
                    double rp2 = EaseOutQuint(t2);
                    double s2 = Lerp(0.22, 0.76, rp2);
                    _scOriginRipple2.ScaleX = s2;
                    _scOriginRipple2.ScaleY = s2;
                    _mapOriginRipple2.Opacity = 0.30 * (1.0 - t2);
                    _txOriginRipple2.X = pOrig.X - 16.0;
                    _txOriginRipple2.Y = pOrig.Y - 16.0;
                }
                else
                {
                    _mapOriginRipple2.Opacity = 0.0;
                }
            }

            if (_mapOriginLabel != null && _txOriginLabel != null)
            {
                if (_cachedOriginLabelText != _originCity)
                {
                    _cachedOriginLabelText = _originCity;
                    _mapOriginLabel.Text = _originCity;
                    _mapOriginLabel.Measure(new System.Windows.Size(double.PositiveInfinity, double.PositiveInfinity));
                    _cachedOriginLabelW = _mapOriginLabel.DesiredSize.Width;
                }
                _mapOriginLabel.Foreground = BrushFromHex(isOn ? "#C8C4BC" : "#DEDAD2");
                double lw = _cachedOriginLabelW;
                double ox = pOrig.X + 9.0;
                if (ox + lw > w - 28.0) ox = pOrig.X - lw - 9.0;
                ox = Math.Max(14.0, Math.Min(w - lw - 20.0, ox));
                double oy = pOrig.Y - 7.0;
                if (oy > h - 38.0 && ox < (w * 0.5 + 44.0) && (ox + lw) > (w * 0.5 - 44.0))
                {
                    oy = h - 42.0;
                }
                oy = Math.Max(34.0, Math.Min(h - 20.0, oy));
                _txOriginLabel.X = ox;
                _txOriginLabel.Y = oy;
            }

            if (_mapDestLabel != null && _txDestLabel != null)
            {
                if (_cachedDestLabelText != _dispDestCity)
                {
                    _cachedDestLabelText = _dispDestCity;
                    _mapDestLabel.Text = _dispDestCity;
                    _mapDestLabel.Measure(new System.Windows.Size(double.PositiveInfinity, double.PositiveInfinity));
                    _cachedDestLabelW = _mapDestLabel.DesiredSize.Width;
                }
                _mapDestLabel.Foreground = BrushFromHex(isOn ? "#DEDAD2" : "#9AA0A8");
                _mapDestLabel.Opacity = destFade;
                double dw = _cachedDestLabelW;
                double lx = ((pDest.X + 12.0 + dw) > (w - 20.0)) ? (pDest.X - dw - 10.0) : (pDest.X + 12.0);
                lx = Math.Max(14.0, Math.Min(w - dw - 20.0, lx));
                double ly = Math.Max(28.0, Math.Min(h - 44.0, pDest.Y - 12.0));
                _txDestLabel.X = lx;
                _txDestLabel.Y = ly;
            }

            if (_mapRouteHeader != null)
            {
                bool showRouteTitle = _mapTargetShowRoute || (z > 0.45);
                _mapRouteHeader.Text = showRouteTitle ? (_originCity + " \u2192 " + _dispDestCity) : _originCity;
            }
            if (_mapOriginIpText != null)
            {
                _mapOriginIpText.Text = string.IsNullOrEmpty(_originIp)
                    ? "Прямой маршрут"
                    : ("Без VPN: " + _originIp);
                _mapOriginIpText.ToolTip = string.Format("{0} ({1:F2}, {2:F2}) \u2192 {3} ({4:F2}, {5:F2})",
                    _originCity, _originLat, _originLon, _dispDestCity, _dispDestLat, _dispDestLon);
            }
        }
    }
}
